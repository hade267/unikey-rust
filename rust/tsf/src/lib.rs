#![cfg(windows)]

mod edit;
mod register;
mod service;
mod settings;

pub use register::{LANGID_VIETNAMESE, PROFILE_GUID};

use std::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicUsize, Ordering},
};
use windows::Win32::{
    Foundation::{
        BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_POINTER, HMODULE,
        S_FALSE, S_OK,
    },
    System::{
        Com::{IClassFactory, IClassFactory_Impl},
        LibraryLoader::DisableThreadLibraryCalls,
        SystemServices::DLL_PROCESS_ATTACH,
    },
    UI::TextServices::ITfTextInputProcessorEx,
};
use windows::core::{GUID, HRESULT, IUnknown, Interface, Result, implement};

pub const CLASS_ID: GUID = GUID::from_u128(0x8ad629ed_2e8b_4fef_897a_06cbc77eefc7);
static MODULE: AtomicUsize = AtomicUsize::new(0);
static OBJECTS: AtomicUsize = AtomicUsize::new(0);
static LOCKS: AtomicUsize = AtomicUsize::new(0);

struct Lifetime;

impl Lifetime {
    fn new() -> Self {
        OBJECTS.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for Lifetime {
    fn drop(&mut self) {
        OBJECTS.fetch_sub(1, Ordering::AcqRel);
    }
}

#[implement(IClassFactory)]
struct Factory {
    _lifetime: Lifetime,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Option<&IUnknown>,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if out.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        // COM gives us writable storage for one owned interface pointer.
        unsafe {
            out.write(ptr::null_mut());
        }
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let service: ITfTextInputProcessorEx = service::Processor::new().into();
        unsafe { service.query(iid, out).ok() }
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            LOCKS.fetch_add(1, Ordering::AcqRel);
        } else {
            let mut locks = LOCKS.load(Ordering::Acquire);
            while locks != 0 {
                match LOCKS.compare_exchange_weak(
                    locks,
                    locks - 1,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                ) {
                    Ok(_) => break,
                    Err(current) => locks = current,
                }
            }
        }
        Ok(())
    }
}

/// DLL entry point storing the module handle for COM/TSF registration.
///
/// # Safety
/// Called by the Windows loader according to the `DllMain` contract.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllMain(
    module: HMODULE,
    reason: u32,
    _reserved: *mut c_void,
) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        MODULE.store(module.0 as usize, Ordering::Release);
        let _ = unsafe { DisableThreadLibraryCalls(module) };
    }
    BOOL(1)
}

/// COM entry point for the UniKey text service's in-process class factory.
///
/// # Safety
/// Called by COM with valid GUID pointers and a writable output interface slot.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() || class.is_null() || iid.is_null() {
        return E_POINTER;
    }
    unsafe {
        out.write(ptr::null_mut());
    }
    if unsafe { *class } != CLASS_ID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory {
        _lifetime: Lifetime::new(),
    }
    .into();
    unsafe { factory.query(iid, out) }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if OBJECTS.load(Ordering::Acquire) == 0 && LOCKS.load(Ordering::Acquire) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    let raw = MODULE.load(Ordering::Acquire);
    if raw == 0 {
        return E_FAIL;
    }
    match register::register_server(HMODULE(raw as *mut c_void)) {
        Ok(()) => S_OK,
        Err(error) => error.code(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    match register::unregister_server() {
        Ok(()) => S_OK,
        Err(error) => error.code(),
    }
}

#[cfg(test)]
mod tests {
    // Both integration tests create objects counted by DllCanUnloadNow.
    static COM_LIFETIME_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    use super::*;
    use crate::settings::Settings;
    use unikey_core::Method;
    use windows::{
        Win32::{
            Foundation::{LPARAM, WPARAM},
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoRegisterClassObject, CoRevokeClassObject, CoUninitialize, REGCLS_MULTIPLEUSE,
            },
            UI::{
                Input::KeyboardAndMouse::{HKL, SetKeyboardState},
                TextServices::{
                    CLSID_TF_InputProcessorProfiles, CLSID_TF_ThreadMgr,
                    GUID_COMPARTMENT_KEYBOARD_DISABLED, ITfCompartmentMgr, ITfContext,
                    ITfEditSession, ITfEditSession_Impl, ITfInputProcessorProfileMgr,
                    ITfKeyEventSink, ITfTextInputProcessor, ITfTextInputProcessorEx, ITfThreadMgr,
                    TF_ES_READ, TF_ES_SYNC, TF_INPUTPROCESSORPROFILE,
                    TF_PROFILETYPE_INPUTPROCESSOR, TF_RP_LOCALPROCESS, TF_URP_LOCALPROCESS,
                },
            },
        },
        core::VARIANT,
    };

    struct ComGuard;
    impl Drop for ComGuard {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    struct LocalProfileGuard {
        profiles: ITfInputProcessorProfileMgr,
    }
    impl Drop for LocalProfileGuard {
        fn drop(&mut self) {
            let _ = unsafe {
                self.profiles.UnregisterProfile(
                    &CLASS_ID,
                    LANGID_VIETNAMESE,
                    &PROFILE_GUID,
                    TF_URP_LOCALPROCESS,
                )
            };
        }
    }

    struct ClassRegGuard(u32);
    impl Drop for ClassRegGuard {
        fn drop(&mut self) {
            let _ = unsafe { CoRevokeClassObject(self.0) };
        }
    }

    #[implement(ITfEditSession)]
    struct ReadAllSession {
        context: ITfContext,
        out: std::rc::Rc<std::cell::RefCell<String>>,
    }

    impl ITfEditSession_Impl for ReadAllSession_Impl {
        fn DoEditSession(&self, cookie: u32) -> Result<()> {
            let start = unsafe { self.context.GetStart(cookie)? };
            let end = unsafe { self.context.GetEnd(cookie)? };
            unsafe {
                start.ShiftEndToRange(
                    cookie,
                    &end,
                    windows::Win32::UI::TextServices::TF_ANCHOR_END,
                )?;
            }
            let mut buf = [0u16; 256];
            let mut got = 0;
            unsafe {
                start.GetText(cookie, 0, &mut buf, &mut got)?;
            }
            *self.out.borrow_mut() = String::from_utf16(&buf[..got as usize]).unwrap();
            Ok(())
        }
    }

    fn read_context_text(context: &ITfContext, client_id: u32) -> String {
        let out = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
        let session: ITfEditSession = ReadAllSession {
            context: context.clone(),
            out: out.clone(),
        }
        .into();
        let _ = unsafe { context.RequestEditSession(client_id, &session, TF_ES_SYNC | TF_ES_READ) };
        let result = out.borrow().clone();
        drop(session);
        result
    }

    fn send_key(sink: &ITfKeyEventSink, context: &ITfContext, ch: char) -> bool {
        let (vk, shift): (u8, bool) = match ch {
            '\u{8}' => (0x08, false),
            '\u{1b}' => (0x1b, false),
            ' ' => (0x20, false),
            'a'..='z' => (ch.to_ascii_uppercase() as u8, false),
            'A'..='Z' => (ch as u8, true),
            '0'..='9' => (ch as u8, false),
            _ => panic!("unsupported test key: {ch:?}"),
        };
        let mut state = [0u8; 256];
        if shift {
            state[0x10] = 0x80;
        }
        unsafe { SetKeyboardState(&state).unwrap() };
        let eaten = unsafe {
            sink.OnTestKeyDown(context, WPARAM(vk as usize), LPARAM(0))
                .unwrap()
        };
        if !eaten.as_bool() {
            return false;
        }
        unsafe {
            sink.OnKeyDown(context, WPARAM(vk as usize), LPARAM(0))
                .unwrap()
                .as_bool()
        }
    }

    #[test]
    fn exported_factory_creates_the_tsf_processor_without_registration() {
        let _guard = COM_LIFETIME_TESTS.lock().unwrap();
        let mut value = ptr::null_mut();
        unsafe {
            assert_eq!(
                DllGetClassObject(&GUID::zeroed(), &IClassFactory::IID, &mut value),
                CLASS_E_CLASSNOTAVAILABLE
            );
            DllGetClassObject(&CLASS_ID, &IClassFactory::IID, &mut value)
                .ok()
                .unwrap();
            let factory = IClassFactory::from_raw(value);
            let processor: ITfTextInputProcessorEx = factory.CreateInstance(None).unwrap();
            let _base: ITfTextInputProcessor = processor.cast().unwrap();
            assert_eq!(DllCanUnloadNow(), S_FALSE);
            processor.Deactivate().unwrap();
            drop(processor);
            factory.LockServer(true).unwrap();
            assert_eq!(DllCanUnloadNow(), S_FALSE);
            factory.LockServer(false).unwrap();
            drop(factory);
        }
        assert_eq!(DllCanUnloadNow(), S_OK);
    }

    #[test]
    fn tsf_registers_local_profile_and_composes_in_real_tsf_context() {
        let _guard = COM_LIFETIME_TESTS.lock().unwrap();
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        }
        let _com = ComGuard;

        // Verify in-process COM class registration + local TSF profile registration work without admin.
        let factory: IClassFactory = Factory {
            _lifetime: Lifetime::new(),
        }
        .into();
        let reg_cookie = unsafe {
            CoRegisterClassObject(
                &CLASS_ID,
                &factory,
                CLSCTX_INPROC_SERVER,
                REGCLS_MULTIPLEUSE,
            )
            .unwrap()
        };
        let _reg_guard = ClassRegGuard(reg_cookie);

        let profiles: ITfInputProcessorProfileMgr = unsafe {
            CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER).unwrap()
        };
        let desc: Vec<u16> = "UniKey Rust Test".encode_utf16().collect();
        unsafe {
            profiles
                .RegisterProfile(
                    &CLASS_ID,
                    LANGID_VIETNAMESE,
                    &PROFILE_GUID,
                    &desc,
                    &[],
                    0,
                    HKL::default(),
                    0,
                    true,
                    TF_RP_LOCALPROCESS,
                )
                .unwrap();
        }
        let _profile_guard = LocalProfileGuard { profiles };

        let mut profile = TF_INPUTPROCESSORPROFILE::default();
        unsafe {
            _profile_guard
                .profiles
                .GetProfile(
                    TF_PROFILETYPE_INPUTPROCESSOR,
                    LANGID_VIETNAMESE,
                    &CLASS_ID,
                    &PROFILE_GUID,
                    HKL::default(),
                    &mut profile,
                )
                .unwrap();
        }
        assert_eq!(profile.clsid, CLASS_ID);
        assert_eq!(profile.guidProfile, PROFILE_GUID);
        assert_eq!(profile.langid, LANGID_VIETNAMESE);

        // Create real TSF thread manager + document manager + default backing-store context.
        let thread_mgr: ITfThreadMgr =
            unsafe { CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER).unwrap() };
        let client_id = unsafe { thread_mgr.Activate().unwrap() };
        struct ThreadMgrGuard<'a>(&'a ITfThreadMgr);
        impl Drop for ThreadMgrGuard<'_> {
            fn drop(&mut self) {
                let _ = unsafe { self.0.Deactivate() };
            }
        }
        let _tm_guard = ThreadMgrGuard(&thread_mgr);

        let doc_mgr = unsafe { thread_mgr.CreateDocumentMgr().unwrap() };
        let mut ctx = None;
        let mut edit_cookie = 0;
        unsafe {
            doc_mgr
                .CreateContext(client_id, 0, None, &mut ctx, &mut edit_cookie)
                .unwrap();
        }
        let ctx = ctx.unwrap();
        unsafe {
            doc_mgr.Push(&ctx).unwrap();
            thread_mgr.SetFocus(&doc_mgr).unwrap();
        }

        let sink: ITfKeyEventSink = service::KeySink {
            id: client_id,
            document: std::rc::Rc::new(std::cell::RefCell::new(edit::Document::with_settings(
                settings::SettingsSync::fixed(Settings {
                    method: Method::Telex,
                    enabled: true,
                    modern: false,
                    spell_check: true,
                    free_marking: true,
                    macro_in_english: false,
                    macro_file: None,
                    ..Settings::default()
                }),
            ))),
            _lifetime: Lifetime::new(),
        }
        .into();

        // 1. Vietnamese Telex composition through real Windows TSF ITfContext + ITfEditSession.
        for ch in "tieesng Vieejt".chars() {
            assert!(
                send_key(&sink, &ctx, ch),
                "key {ch:?} was not handled; text={:?}",
                read_context_text(&ctx, client_id)
            );
        }
        assert_eq!(read_context_text(&ctx, client_id), "tiếng Việt");

        // 2. Backspace removes one visible character.
        assert!(send_key(&sink, &ctx, '\u{8}'));
        assert_eq!(read_context_text(&ctx, client_id), "tiếng Việ");

        // 3. Escape restores raw keystrokes of the current word.
        for ch in " hoaf".chars() {
            assert!(send_key(&sink, &ctx, ch));
        }
        assert_eq!(read_context_text(&ctx, client_id), "tiếng Việ hòa");
        assert!(send_key(&sink, &ctx, '\u{1b}'));
        assert_eq!(read_context_text(&ctx, client_id), "tiếng Việ hoaf");

        // 4. Disabled keyboard compartment prevents the service from modifying text.
        let comp_mgr: ITfCompartmentMgr = ctx.cast().unwrap();
        let disabled = unsafe {
            comp_mgr
                .GetCompartment(&GUID_COMPARTMENT_KEYBOARD_DISABLED)
                .unwrap()
        };
        unsafe {
            disabled.SetValue(client_id, &VARIANT::from(1i32)).unwrap();
        }
        assert!(!send_key(&sink, &ctx, 'a'));
        assert_eq!(read_context_text(&ctx, client_id), "tiếng Việ hoaf");

        // 5. Disabled settings pass keys through without claiming them.
        let disabled_sink: ITfKeyEventSink = service::KeySink {
            id: client_id,
            document: std::rc::Rc::new(std::cell::RefCell::new(edit::Document::with_settings(
                settings::SettingsSync::fixed(Settings {
                    method: Method::Telex,
                    enabled: false,
                    modern: false,
                    spell_check: true,
                    free_marking: true,
                    macro_in_english: false,
                    macro_file: None,
                    ..Settings::default()
                }),
            ))),
            _lifetime: Lifetime::new(),
        }
        .into();
        unsafe {
            disabled.SetValue(client_id, &VARIANT::from(0i32)).unwrap();
        }
        assert!(!send_key(&disabled_sink, &ctx, 'a'));
        assert_eq!(read_context_text(&ctx, client_id), "tiếng Việ hoaf");

        unsafe {
            doc_mgr
                .Pop(windows::Win32::UI::TextServices::TF_POPF_ALL)
                .unwrap();
        }
    }
}
