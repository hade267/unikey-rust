//! Pure-Rust COFF `.rsrc` builder that embeds:
//! - Multi-size 32-bit ARGB application icon (`RT_ICON` 16/32/48 + `RT_GROUP_ICON` #1)
//! - Windows Application Manifest (`RT_MANIFEST` #1: ComCtl32 v6 + Per-Monitor DPI v2 + requireAdministrator)
//! - File/product versions and attribution (`RT_VERSION` #1)
//!
//! Emits a standalone COFF object directly into `unikey-rust.exe` with zero external tools.

use std::{env, fs, path::PathBuf};

fn build_manifest(require_admin: bool) -> String {
    let level = if require_admin {
        "requireAdministrator"
    } else {
        "asInvoker"
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="1.0.0.0" processorArchitecture="*" name="UniKeyRust.App" type="win32"/>
  <description>UniKey Rust Vietnamese Input Method</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="{level}" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
    </windowsSettings>
  </application>
</assembly>
"#
    )
}

type ResourceItem<'a> = (u32, &'a [u8]);
type ResourceType<'a> = (u32, &'a [ResourceItem<'a>]);

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let (machine, reloc_type): (u16, u16) = match arch.as_str() {
        "x86_64" => (0x8664, 3), // IMAGE_FILE_MACHINE_AMD64, IMAGE_REL_AMD64_ADDR32NB
        "x86" => (0x014c, 7),    // IMAGE_FILE_MACHINE_I386, IMAGE_REL_I386_DIR32NB
        "aarch64" => (0xaa64, 2),
        _ => return,
    };

    let icon16 = render_icon_dib(16);
    let icon32 = render_icon_dib(32);
    let icon48 = render_icon_dib(48);
    let group = build_group_icon(&[
        (16, icon16.len(), 1),
        (32, icon32.len(), 2),
        (48, icon48.len(), 3),
    ]);

    let require_admin = env::var("PROFILE").as_deref() == Ok("release");
    let manifest = build_manifest(require_admin);
    let version = env::var("CARGO_PKG_VERSION").expect("package version missing");
    let components = ["MAJOR", "MINOR", "PATCH"].map(|part| {
        env::var(format!("CARGO_PKG_VERSION_{part}"))
            .expect("version component missing")
            .parse::<u16>()
            .expect("Windows version components must fit in 16 bits")
    });
    let version_info = build_version_info(&version, components);

    // Resource types MUST be sorted in ascending numeric order: 3, 14, 16, 24.
    let types: &[ResourceType<'_>] = &[
        (3, &[(1, &icon16), (2, &icon32), (3, &icon48)]), // RT_ICON
        (14, &[(1, &group)]),                             // RT_GROUP_ICON
        (16, &[(1, &version_info)]),                      // RT_VERSION
        (24, &[(1, manifest.as_bytes())]),                // RT_MANIFEST
    ];

    let obj = build_rsrc_coff(machine, reloc_type, types);
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let path = out_dir.join("unikey_resources.o");
    fs::write(&path, obj).expect("write resource object");
    println!("cargo:rustc-link-arg-bin=unikey-rust={}", path.display());
}

// Version blocks use byte lengths except that string values count UTF-16 units.
// Keys, values and child blocks start on DWORD boundaries as required by Win32.
fn version_block(
    key: &str,
    kind: u16,
    value_length: u16,
    value: &[u8],
    children: &[Vec<u8>],
) -> Vec<u8> {
    let mut block = vec![0, 0];
    block.extend_from_slice(&value_length.to_le_bytes());
    block.extend_from_slice(&kind.to_le_bytes());
    for unit in key.encode_utf16().chain([0]) {
        block.extend_from_slice(&unit.to_le_bytes());
    }
    while !block.len().is_multiple_of(4) {
        block.push(0);
    }
    block.extend_from_slice(value);
    for child in children {
        while !block.len().is_multiple_of(4) {
            block.push(0);
        }
        block.extend_from_slice(child);
    }
    let length = u16::try_from(block.len()).expect("version block too large");
    block[..2].copy_from_slice(&length.to_le_bytes());
    block
}

fn build_version_info(version: &str, [major, minor, patch]: [u16; 3]) -> Vec<u8> {
    let ms = (u32::from(major) << 16) | u32::from(minor);
    let ls = u32::from(patch) << 16;
    let fixed: Vec<u8> = [
        0xfeef_04bd,
        0x0001_0000, // signature, structure version
        ms,
        ls,
        ms,
        ls, // file and product versions
        0x3f,
        u32::from(version.contains('-')) * 2, // flags mask, prerelease flag
        0x0004_0004,
        1,
        0,
        0,
        0, // Windows NT/Win32, application, subtype, date
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let strings: Vec<Vec<u8>> = [
        ("CompanyName", "UniKey Rust contributors"),
        ("FileDescription", "UniKey Rust Vietnamese Input Method"),
        ("FileVersion", version),
        ("InternalName", "unikey-rust"),
        (
            "LegalCopyright",
            "UniKey: Phạm Kim Long; UniKey Rust contributors. GNU GPL v2.",
        ),
        ("OriginalFilename", "unikey-rust.exe"),
        ("ProductName", "UniKey Rust"),
        ("ProductVersion", version),
        (
            "Comments",
            "GNU GPL v2; source: https://github.com/hade267/unikey-rust",
        ),
    ]
    .into_iter()
    .map(|(key, text)| {
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let bytes: Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        version_block(key, 1, units.len() as u16, &bytes, &[])
    })
    .collect();
    let table = version_block("040904b0", 1, 0, &[], &strings); // en-US, Unicode
    let string_info = version_block("StringFileInfo", 1, 0, &[], &[table]);
    let translation = version_block("Translation", 0, 4, &[0x09, 0x04, 0xb0, 0x04], &[]);
    let var_info = version_block("VarFileInfo", 1, 0, &[], &[translation]);
    version_block(
        "VS_VERSION_INFO",
        0,
        fixed.len() as u16,
        &fixed,
        &[string_info, var_info],
    )
}

fn build_group_icon(entries: &[(u8, usize, u16)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(6 + entries.len() * 14);
    out.extend_from_slice(&0u16.to_le_bytes()); // idReserved
    out.extend_from_slice(&1u16.to_le_bytes()); // idType = 1 (ICON)
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for &(size, bytes, id) in entries {
        out.push(size); // bWidth
        out.push(size); // bHeight
        out.push(0); // bColorCount
        out.push(0); // bReserved
        out.extend_from_slice(&1u16.to_le_bytes()); // wPlanes
        out.extend_from_slice(&32u16.to_le_bytes()); // wBitCount
        out.extend_from_slice(&(bytes as u32).to_le_bytes()); // dwBytesInRes
        out.extend_from_slice(&id.to_le_bytes()); // nId
    }
    out
}

/// Renders a crisp 32-bit BGRA rounded red "V" badge as a Windows RT_ICON DIB
/// (40-byte BITMAPINFOHEADER + bottom-up XOR BGRA pixels + DWORD-aligned AND mask).
fn render_icon_dib(size: usize) -> Vec<u8> {
    let mask_row_bytes = size.div_ceil(32) * 4;
    let xor_bytes = size * size * 4;
    let and_bytes = size * mask_row_bytes;
    let mut dib = Vec::with_capacity(40 + xor_bytes + and_bytes);

    // BITMAPINFOHEADER (40 bytes)
    dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
    dib.extend_from_slice(&(size as i32).to_le_bytes()); // biWidth
    dib.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // biHeight (XOR + AND)
    dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    dib.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
    dib.extend_from_slice(&((xor_bytes + and_bytes) as u32).to_le_bytes()); // biSizeImage
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());

    let top = (239.0f32, 68.0f32, 68.0f32);
    let bot = (185.0f32, 28.0f32, 28.0f32);
    let rim = (153.0f32, 27.0f32, 27.0f32);

    let mut and_mask = vec![0u8; and_bytes];
    let scale = 32.0 / size as f32;

    // Bottom-up rows for Windows DIB
    for row in 0..size {
        let y = size - 1 - row;
        for x in 0..size {
            let mut r_acc = 0.0f32;
            let mut g_acc = 0.0f32;
            let mut b_acc = 0.0f32;
            let mut a_acc = 0.0f32;

            for sy in 0..4 {
                for sx in 0..4 {
                    let px = (x as f32 + (sx as f32 + 0.5) * 0.25) * scale;
                    let py = (y as f32 + (sy as f32 + 0.5) * 0.25) * scale;
                    let d = sd_rounded_box(px - 16.0, py - 16.0, 14.5, 14.5, 6.5);
                    if d <= 0.0 {
                        let t = (py / 32.0).clamp(0.0, 1.0);
                        let (mut r, mut g, mut b) = if d > -1.2 {
                            rim
                        } else {
                            (
                                top.0 + (bot.0 - top.0) * t,
                                top.1 + (bot.1 - top.1) * t,
                                top.2 + (bot.2 - top.2) * t,
                            )
                        };
                        if glyph_v(px, py) {
                            r = 255.0;
                            g = 255.0;
                            b = 255.0;
                        }
                        r_acc += r;
                        g_acc += g;
                        b_acc += b;
                        a_acc += 1.0;
                    }
                }
            }

            if a_acc > 0.0 {
                // Non-premultiplied BGRA for 32-bit Windows .ico DIBs
                let r = (r_acc / a_acc).round().clamp(0.0, 255.0) as u8;
                let g = (g_acc / a_acc).round().clamp(0.0, 255.0) as u8;
                let b = (b_acc / a_acc).round().clamp(0.0, 255.0) as u8;
                let a = ((a_acc / 16.0) * 255.0).round().clamp(0.0, 255.0) as u8;
                dib.extend_from_slice(&[b, g, r, a]);
            } else {
                dib.extend_from_slice(&[0, 0, 0, 0]);
                // Transparent pixel: set AND mask bit to 1
                and_mask[row * mask_row_bytes + (x / 8)] |= 0x80 >> (x % 8);
            }
        }
    }

    dib.extend_from_slice(&and_mask);
    dib
}

fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, radius: f32) -> f32 {
    let qx = px.abs() - bx + radius;
    let qy = py.abs() - by + radius;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - radius
}

fn dist_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    let dx = pax - bax * h;
    let dy = pay - bay * h;
    (dx * dx + dy * dy).sqrt()
}

fn glyph_v(x: f32, y: f32) -> bool {
    if !(7.5..=24.5).contains(&y) {
        return false;
    }
    let left = dist_segment(x, y, 9.6, 8.8, 16.0, 23.4);
    let right = dist_segment(x, y, 22.4, 8.8, 16.0, 23.4);
    left.min(right) <= 2.15
}

fn build_rsrc_coff(machine: u16, reloc_type: u16, types: &[ResourceType<'_>]) -> Vec<u8> {
    let mut rsrc = Vec::new();
    let push_dir = |buf: &mut Vec<u8>, count: u16| {
        buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
        buf.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
        buf.extend_from_slice(&0u16.to_le_bytes()); // MajorVersion
        buf.extend_from_slice(&0u16.to_le_bytes()); // MinorVersion
        buf.extend_from_slice(&0u16.to_le_bytes()); // NumberOfNamedEntries
        buf.extend_from_slice(&count.to_le_bytes()); // NumberOfIdEntries
    };
    let push_entry = |buf: &mut Vec<u8>, id: u32, offset: u32| {
        buf.extend_from_slice(&id.to_le_bytes());
        buf.extend_from_slice(&offset.to_le_bytes());
    };
    let patch_u32 = |buf: &mut [u8], pos: usize, value: u32| {
        buf[pos..pos + 4].copy_from_slice(&value.to_le_bytes());
    };

    // Level 1: Root directory (types)
    push_dir(&mut rsrc, types.len() as u16);
    let mut type_patch_positions = Vec::with_capacity(types.len());
    for &(type_id, _) in types {
        push_entry(&mut rsrc, type_id, 0);
        type_patch_positions.push(rsrc.len() - 4);
    }

    // Level 2: Per-type ID directories
    let mut id_patch_positions: Vec<(usize, &[u8])> = Vec::new();
    for (idx, &(_, items)) in types.iter().enumerate() {
        let dir_offset = rsrc.len() as u32;
        patch_u32(
            &mut rsrc,
            type_patch_positions[idx],
            0x8000_0000 | dir_offset,
        );
        push_dir(&mut rsrc, items.len() as u16);
        for &(item_id, payload) in items {
            push_entry(&mut rsrc, item_id, 0);
            id_patch_positions.push((rsrc.len() - 4, payload));
        }
    }

    // Level 3: Per-item Language directories (en-US = 0x0409)
    let mut lang_patch_positions: Vec<(usize, &[u8])> = Vec::new();
    for &(patch_pos, payload) in &id_patch_positions {
        let dir_offset = rsrc.len() as u32;
        patch_u32(&mut rsrc, patch_pos, 0x8000_0000 | dir_offset);
        push_dir(&mut rsrc, 1);
        push_entry(&mut rsrc, 0x0409, 0);
        lang_patch_positions.push((rsrc.len() - 4, payload));
    }

    // Leaf IMAGE_RESOURCE_DATA_ENTRY entries
    let mut data_entries: Vec<(usize, &[u8])> = Vec::new();
    for &(patch_pos, payload) in &lang_patch_positions {
        let entry_offset = rsrc.len();
        patch_u32(&mut rsrc, patch_pos, entry_offset as u32);
        rsrc.extend_from_slice(&0u32.to_le_bytes()); // OffsetToData (patched + relocated)
        rsrc.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        rsrc.extend_from_slice(&65001u32.to_le_bytes()); // CodePage
        rsrc.extend_from_slice(&0u32.to_le_bytes()); // Reserved
        data_entries.push((entry_offset, payload));
    }

    // Payloads (4-byte aligned) + collect relocations
    let mut relocations: Vec<u32> = Vec::with_capacity(data_entries.len());
    for &(entry_offset, payload) in &data_entries {
        while !rsrc.len().is_multiple_of(4) {
            rsrc.push(0);
        }
        let payload_offset = rsrc.len() as u32;
        patch_u32(&mut rsrc, entry_offset, payload_offset);
        relocations.push(entry_offset as u32);
        rsrc.extend_from_slice(payload);
    }
    while !rsrc.len().is_multiple_of(4) {
        rsrc.push(0);
    }

    let raw_ptr = 60u32; // 20-byte COFF header + 40-byte section header
    let reloc_ptr = raw_ptr + rsrc.len() as u32;
    let sym_ptr = reloc_ptr + (relocations.len() as u32) * 10;

    let mut obj = Vec::with_capacity(sym_ptr as usize + 18 + 4);

    // COFF File Header (20 bytes)
    obj.extend_from_slice(&machine.to_le_bytes());
    obj.extend_from_slice(&1u16.to_le_bytes()); // NumberOfSections
    obj.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    obj.extend_from_slice(&sym_ptr.to_le_bytes()); // PointerToSymbolTable
    obj.extend_from_slice(&1u32.to_le_bytes()); // NumberOfSymbols
    obj.extend_from_slice(&0u16.to_le_bytes()); // SizeOfOptionalHeader
    obj.extend_from_slice(&0u16.to_le_bytes()); // Characteristics

    // Section Header ".rsrc" (40 bytes)
    obj.extend_from_slice(b".rsrc\0\0\0");
    obj.extend_from_slice(&0u32.to_le_bytes()); // VirtualSize
    obj.extend_from_slice(&0u32.to_le_bytes()); // VirtualAddress
    obj.extend_from_slice(&(rsrc.len() as u32).to_le_bytes()); // SizeOfRawData
    obj.extend_from_slice(&raw_ptr.to_le_bytes()); // PointerToRawData
    obj.extend_from_slice(&reloc_ptr.to_le_bytes()); // PointerToRelocations
    obj.extend_from_slice(&0u32.to_le_bytes()); // PointerToLinenumbers
    obj.extend_from_slice(&(relocations.len() as u16).to_le_bytes());
    obj.extend_from_slice(&0u16.to_le_bytes()); // NumberOfLinenumbers
    obj.extend_from_slice(&0x4000_0040u32.to_le_bytes()); // INITIALIZED_DATA | MEM_READ

    // Section data
    obj.extend_from_slice(&rsrc);

    // COFF Relocations (10 bytes each)
    for rva in relocations {
        obj.extend_from_slice(&rva.to_le_bytes());
        obj.extend_from_slice(&0u32.to_le_bytes()); // SymbolTableIndex (".rsrc")
        obj.extend_from_slice(&reloc_type.to_le_bytes());
    }

    // Symbol Table: 1 section symbol ".rsrc" (18 bytes)
    obj.extend_from_slice(b".rsrc\0\0\0");
    obj.extend_from_slice(&0u32.to_le_bytes()); // Value
    obj.extend_from_slice(&1i16.to_le_bytes()); // SectionNumber (1-based)
    obj.extend_from_slice(&0u16.to_le_bytes()); // Type
    obj.push(3); // IMAGE_SYM_CLASS_STATIC
    obj.push(0); // NumberOfAuxSymbols

    // Empty String Table (4 bytes)
    obj.extend_from_slice(&4u32.to_le_bytes());

    obj
}
