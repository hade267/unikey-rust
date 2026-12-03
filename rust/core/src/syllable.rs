use crate::vowels::{Shape, Vowel, vowel};

/// Simplified vowel identity (base + shape, ignoring tone and case),
/// matching `VSeqList` in `x-unikey-1.0.4/src/ukengine/ukengine.cpp`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum V {
    A,
    Ar, // â
    Ab, // ă
    E,
    Er, // ê
    I,
    O,
    Or, // ô
    Oh, // ơ
    U,
    Uh, // ư
    Y,
}

impl V {
    pub(crate) fn from_vowel(v: Vowel) -> Self {
        match (v.base, v.shape) {
            ('a', Shape::Plain) => Self::A,
            ('a', Shape::Roof) => Self::Ar,
            ('a', Shape::Bowl) => Self::Ab,
            ('e', Shape::Plain) => Self::E,
            ('e', Shape::Roof) => Self::Er,
            ('i', _) => Self::I,
            ('o', Shape::Plain) => Self::O,
            ('o', Shape::Roof) => Self::Or,
            ('o', Shape::Horn) => Self::Oh,
            ('u', Shape::Plain) => Self::U,
            ('u', Shape::Horn) => Self::Uh,
            ('y', _) => Self::Y,
            _ => unreachable!("invalid vowel base/shape combination"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Cons {
    B,
    C,
    Ch,
    D,
    Dd,
    Dz,
    G,
    Gh,
    Gi,
    Gin,
    H,
    K,
    Kh,
    L,
    M,
    N,
    Ng,
    Ngh,
    Nh,
    P,
    Ph,
    Q,
    Qu,
    R,
    S,
    T,
    Th,
    Tr,
    V,
    X,
}

impl Cons {
    pub(crate) fn is_stop_coda(self) -> bool {
        matches!(self, Self::C | Self::Ch | Self::P | Self::T)
    }

    pub(crate) fn is_coda(self) -> bool {
        matches!(
            self,
            Self::C | Self::Ch | Self::M | Self::N | Self::Ng | Self::Nh | Self::P | Self::T
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct VSeqEntry {
    pub seq: &'static [V],
    pub complete: bool,
    pub con_suffix: bool,
}

/// Exact Vietnamese vowel-cluster table from `x-unikey-1.0.4/src/ukengine/ukengine.cpp` (`VSeqList`).
const VSEQ_LIST: &[VSeqEntry] = &[
    // Single vowels
    VSeqEntry {
        seq: &[V::A],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::Ar],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::Ab],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::E],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::Er],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::I],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::O],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::Or],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::Oh],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::U],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::Uh],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::Y],
        complete: true,
        con_suffix: true,
    },
    // Double vowels
    VSeqEntry {
        seq: &[V::A, V::I],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::A, V::O],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::A, V::U],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::A, V::Y],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::Ar, V::U],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::Ar, V::Y],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::E, V::O],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::E, V::U],
        complete: false,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::Er, V::U],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::I, V::A],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::I, V::E],
        complete: false,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::I, V::Er],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::I, V::U],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::O, V::A],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::O, V::Ab],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::O, V::E],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::O, V::I],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::Or, V::I],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::Oh, V::I],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::U, V::A],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::U, V::Ar],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::U, V::E],
        complete: false,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::U, V::Er],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::U, V::I],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::U, V::O],
        complete: false,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::U, V::Or],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::U, V::Oh],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::U, V::U],
        complete: false,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::U, V::Y],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::Uh, V::A],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::Uh, V::I],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::Uh, V::O],
        complete: false,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::Uh, V::Oh],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::Uh, V::U],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::Y, V::E],
        complete: false,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::Y, V::Er],
        complete: true,
        con_suffix: true,
    },
    // Triple vowels
    VSeqEntry {
        seq: &[V::I, V::E, V::U],
        complete: false,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::I, V::Er, V::U],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::O, V::A, V::I],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::O, V::A, V::Y],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::O, V::E, V::O],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::U, V::A, V::Y],
        complete: false,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::U, V::Ar, V::Y],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::U, V::O, V::I],
        complete: false,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::U, V::O, V::U],
        complete: false,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::U, V::Or, V::I],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::U, V::Oh, V::I],
        complete: false,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::U, V::Oh, V::U],
        complete: false,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::U, V::Y, V::A],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::U, V::Y, V::E],
        complete: false,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::U, V::Y, V::Er],
        complete: true,
        con_suffix: true,
    },
    VSeqEntry {
        seq: &[V::U, V::Y, V::U],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::Uh, V::O, V::I],
        complete: false,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::Uh, V::O, V::U],
        complete: false,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::Uh, V::Oh, V::I],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::Uh, V::Oh, V::U],
        complete: true,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::Y, V::E, V::U],
        complete: false,
        con_suffix: false,
    },
    VSeqEntry {
        seq: &[V::Y, V::Er, V::U],
        complete: true,
        con_suffix: false,
    },
];

pub(crate) fn lookup_vseq(seq: &[V]) -> Option<VSeqEntry> {
    VSEQ_LIST.iter().copied().find(|entry| entry.seq == seq)
}

pub(crate) fn lookup_cseq(chars: &[char]) -> Option<Cons> {
    let mut lower = ['\0'; 3];
    if chars.is_empty() || chars.len() > 3 {
        return None;
    }
    for (slot, &ch) in lower.iter_mut().zip(chars) {
        *slot = match ch {
            'Đ' => 'đ',
            'đ' => 'đ',
            'A'..='Z' => ch.to_ascii_lowercase(),
            'a'..='z' => ch,
            _ => return None,
        };
    }
    Some(match &lower[..chars.len()] {
        ['b'] => Cons::B,
        ['c'] => Cons::C,
        ['c', 'h'] => Cons::Ch,
        ['d'] => Cons::D,
        ['đ'] => Cons::Dd,
        ['d', 'z'] => Cons::Dz,
        ['g'] => Cons::G,
        ['g', 'h'] => Cons::Gh,
        ['g', 'i'] => Cons::Gi,
        ['g', 'i', 'n'] => Cons::Gin,
        ['h'] => Cons::H,
        ['k'] => Cons::K,
        ['k', 'h'] => Cons::Kh,
        ['l'] => Cons::L,
        ['m'] => Cons::M,
        ['n'] => Cons::N,
        ['n', 'g'] => Cons::Ng,
        ['n', 'g', 'h'] => Cons::Ngh,
        ['n', 'h'] => Cons::Nh,
        ['p'] => Cons::P,
        ['p', 'h'] => Cons::Ph,
        ['q'] => Cons::Q,
        ['q', 'u'] => Cons::Qu,
        ['r'] => Cons::R,
        ['s'] => Cons::S,
        ['t'] => Cons::T,
        ['t', 'h'] => Cons::Th,
        ['t', 'r'] => Cons::Tr,
        ['v'] => Cons::V,
        ['x'] => Cons::X,
        _ => return None,
    })
}

pub(crate) fn is_valid_cv(c1: Cons, v: &[V]) -> bool {
    if (c1 == Cons::Gi && v.first() == Some(&V::I)) || (c1 == Cons::Qu && v.first() == Some(&V::U))
    {
        return false;
    }
    if c1 == Cons::K {
        return matches!(
            v,
            [V::E]
                | [V::I]
                | [V::Y]
                | [V::Er]
                | [V::E, V::O]
                | [V::E, V::U]
                | [V::Er, V::U]
                | [V::I, V::A]
                | [V::I, V::E]
                | [V::I, V::Er]
                | [V::I, V::E, V::U]
                | [V::I, V::Er, V::U]
        );
    }
    true
}

/// Exact `VCPairList` from `x-unikey-1.0.4/src/ukengine/ukengine.cpp`.
pub(crate) fn is_valid_vc(v: &[V], c2: Cons) -> bool {
    let Some(entry) = lookup_vseq(v) else {
        return false;
    };
    if !entry.con_suffix || !c2.is_coda() {
        return false;
    }
    use Cons::{C, Ch, M, N, Ng, Nh, P, T};
    match v {
        [V::A] => matches!(c2, C | Ch | M | N | Ng | Nh | P | T),
        [V::Ar] | [V::Ab] => matches!(c2, C | M | N | Ng | P | T),
        [V::E] => matches!(c2, C | Ch | M | N | Ng | Nh | P | T),
        [V::Er] => matches!(c2, C | Ch | M | N | Nh | P | T),
        [V::I] => matches!(c2, C | Ch | M | N | Nh | P | T),
        [V::O] | [V::Or] => matches!(c2, C | M | N | Ng | P | T),
        [V::Oh] => matches!(c2, M | N | P | T),
        [V::U] => matches!(c2, C | M | N | Ng | P | T),
        [V::Uh] => matches!(c2, C | M | N | Ng | T),
        [V::Y] => matches!(c2, T),
        [V::I, V::E] | [V::I, V::Er] => matches!(c2, C | M | N | Ng | P | T),
        [V::O, V::A] => matches!(c2, C | Ch | M | N | Ng | Nh | P | T),
        [V::O, V::Ab] => matches!(c2, C | M | N | Ng | T),
        [V::O, V::E] => matches!(c2, N | T),
        [V::U, V::A] | [V::U, V::Ar] => matches!(c2, N | Ng | T),
        [V::U, V::E] | [V::U, V::Er] => matches!(c2, C | Ch | N | Nh),
        [V::U, V::O] | [V::Uh, V::O] | [V::Uh, V::Oh] => matches!(c2, C | M | N | Ng | P | T),
        [V::U, V::Or] => matches!(c2, C | M | N | Ng | T),
        [V::U, V::Y] => matches!(c2, C | Ch | N | Nh | P | T),
        [V::Y, V::E] => matches!(c2, M | N | Ng | P | T),
        [V::Y, V::Er] => matches!(c2, M | N | Ng | T),
        [V::U, V::Y, V::E] | [V::U, V::Y, V::Er] => matches!(c2, N | T),
        _ => false,
    }
}

pub(crate) fn is_valid_cvc(c1: Option<Cons>, v: &[V], c2: Option<Cons>) -> bool {
    let ok_cv = c1.is_none_or(|c1| is_valid_cv(c1, v));
    let ok_vc = c2.is_none_or(|c2| is_valid_vc(v, c2));
    if ok_cv && ok_vc {
        return true;
    }
    if ok_cv && !ok_vc {
        // Exceptions from `ukengine.cpp:407-417`: quyn/quynh, gieng/giêng.
        if matches!(
            (c1, v, c2),
            (Some(Cons::Qu), [V::Y], Some(Cons::N | Cons::Nh))
                | (Some(Cons::Gi), [V::E] | [V::Er], Some(Cons::N | Cons::Ng))
        ) {
            return true;
        }
    }
    false
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Syllable {
    pub c1: Option<Cons>,
    pub c1_end: usize,
    pub v_start: usize,
    pub v_end: usize,
    pub c2: Option<Cons>,
    pub complete: bool,
}

impl Syllable {
    /// Checks whether a parsed syllable is a complete, valid Vietnamese word at a word boundary
    /// (mirrors `UkEngine::lastWordIsNonVn` in `ukengine.cpp:2282-2321`).
    pub(crate) fn is_complete_word(&self, word: &[char]) -> bool {
        if self.v_start == self.v_end {
            // Standalone consonant / `gi` / `gin`
            return true;
        }
        if !self.complete {
            return false;
        }
        if let Some(c2) = self.c2
            && c2.is_stop_coda()
            && word[self.v_start..self.v_end]
                .iter()
                .filter_map(|&ch| vowel(ch))
                .any(|v| matches!(v.tone, 2..=4))
        {
            return false;
        }
        true
    }
}

/// Parses a word buffer into a valid Vietnamese `C1 - V - C2` syllable,
/// or `None` if it is a non-Vietnamese sequence (`vnw_nonVn`).
pub(crate) fn parse_syllable(word: &[char]) -> Option<Syllable> {
    if word.is_empty() {
        return None;
    }

    // 1. Parse onset consonant C1, handling `qu` and `gi`/`gin` exactly like `ukengine.cpp`.
    let (c1, c1_end) = if word.len() >= 2
        && word[0].eq_ignore_ascii_case(&'q')
        && vowel(word[1]).is_some_and(|v| v.base == 'u' && v.shape == Shape::Plain && v.tone == 0)
    {
        (Some(Cons::Qu), 2)
    } else if word.len() >= 2
        && word[0].eq_ignore_ascii_case(&'g')
        && vowel(word[1]).is_some_and(|v| v.base == 'i')
    {
        if word.len() == 2 {
            // Standalone `gi` (including `gì`, `gí`, `gỉ`, `gĩ`, `gị`)
            return Some(Syllable {
                c1: Some(Cons::Gi),
                c1_end: 2,
                v_start: 2,
                v_end: 2,
                c2: None,
                complete: true,
            });
        }
        if word.len() == 3 && word[2].eq_ignore_ascii_case(&'n') {
            // `gin` / `gìn` (`cs_gin` in `ukengine.cpp`)
            return Some(Syllable {
                c1: Some(Cons::Gin),
                c1_end: 3,
                v_start: 3,
                v_end: 3,
                c2: None,
                complete: true,
            });
        }
        if vowel(word[2]).is_some() {
            // `gi` + vowel cluster (e.g. `gia`, `giang`, `giới`, `giếng`)
            if vowel(word[1]).is_some_and(|v| v.tone != 0) {
                return None;
            }
            (Some(Cons::Gi), 2)
        } else {
            // `g` + vowel `i` + coda (e.g. `gỉ` -> handled above; `ginh`, `git` etc.)
            (Some(Cons::G), 1)
        }
    } else {
        let end = word.iter().take_while(|&&ch| vowel(ch).is_none()).count();
        if end == 0 {
            (None, 0)
        } else {
            (Some(lookup_cseq(&word[..end])?), end)
        }
    };

    // 2. Parse vowel cluster V (0..=3 contiguous vowels).
    let v_start = c1_end;
    let v_len = word[v_start..]
        .iter()
        .take_while(|&&ch| vowel(ch).is_some())
        .count();
    let v_end = v_start + v_len;

    if v_len == 0 {
        // Consonant-only prefix (must consume the whole word)
        return (v_end == word.len()).then_some(Syllable {
            c1,
            c1_end,
            v_start,
            v_end,
            c2: None,
            complete: true,
        });
    }
    if v_len > 3 {
        return None;
    }

    let mut v_buf = [V::A; 3];
    let mut tones = 0usize;
    for (slot, &ch) in v_buf[..v_len].iter_mut().zip(&word[v_start..v_end]) {
        let info = vowel(ch)?;
        if info.tone != 0 {
            tones += 1;
        }
        *slot = V::from_vowel(info);
    }
    if tones > 1 {
        return None;
    }
    let v_slice = &v_buf[..v_len];
    let entry = lookup_vseq(v_slice)?;

    // 3. Parse coda consonant C2 (remaining characters).
    let c2_slice = &word[v_end..];
    let c2 = if c2_slice.is_empty() {
        None
    } else {
        let cs = lookup_cseq(c2_slice)?;
        if !cs.is_coda() {
            return None;
        }
        Some(cs)
    };

    if !is_valid_cvc(c1, v_slice, c2) {
        return None;
    }

    Some(Syllable {
        c1,
        c1_end,
        v_start,
        v_end,
        c2,
        complete: entry.complete,
    })
}
