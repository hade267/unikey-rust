use std::sync::LazyLock;

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(crate) enum Shape {
    #[default]
    Plain,
    Roof,
    Bowl,
    Horn,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Vowel {
    pub(crate) base: char,
    pub(crate) shape: Shape,
    pub(crate) tone: u8,
    uppercase: bool,
}

const ROWS: &[(char, Shape, &str)] = &[
    ('a', Shape::Plain, "AaÁáÀàẢảÃãẠạ"),
    ('a', Shape::Roof, "ÂâẤấẦầẨẩẪẫẬậ"),
    ('a', Shape::Bowl, "ĂăẮắẰằẲẳẴẵẶặ"),
    ('e', Shape::Plain, "EeÉéÈèẺẻẼẽẸẹ"),
    ('e', Shape::Roof, "ÊêẾếỀềỂểỄễỆệ"),
    ('i', Shape::Plain, "IiÍíÌìỈỉĨĩỊị"),
    ('o', Shape::Plain, "OoÓóÒòỎỏÕõỌọ"),
    ('o', Shape::Roof, "ÔôỐốỒồỔổỖỗỘộ"),
    ('o', Shape::Horn, "ƠơỚớỜờỞởỠỡỢợ"),
    ('u', Shape::Plain, "UuÚúÙùỦủŨũỤụ"),
    ('u', Shape::Horn, "ƯưỨứỪừỬửỮữỰự"),
    ('y', Shape::Plain, "YyÝýỲỳỶỷỸỹỴỵ"),
];

static VOWELS: LazyLock<Vec<(char, Vowel)>> = LazyLock::new(|| {
    let mut result = Vec::new();
    for &(base, shape, row) in ROWS {
        for (index, ch) in row.chars().enumerate() {
            result.push((
                ch,
                Vowel {
                    base,
                    shape,
                    tone: (index / 2) as u8,
                    uppercase: index % 2 == 0,
                },
            ));
        }
    }
    result.sort_unstable_by_key(|&(ch, _)| ch);
    result
});

pub(crate) fn vowel(ch: char) -> Option<Vowel> {
    VOWELS
        .binary_search_by_key(&ch, |&(ch, _)| ch)
        .ok()
        .map(|i| VOWELS[i].1)
}

pub(crate) fn with_tone(ch: char, tone: u8) -> char {
    vowel(ch).map_or(ch, |vowel| Vowel { tone, ..vowel }.with_shape(vowel.shape))
}

impl Vowel {
    pub(crate) fn with_shape(self, shape: Shape) -> char {
        ROWS.iter()
            .find(|&&(base, kind, _)| base == self.base && kind == shape)
            .and_then(|&(_, _, row)| {
                row.chars()
                    .nth(usize::from(self.tone) * 2 + usize::from(!self.uppercase))
            })
            .expect("vowel transformations must select an existing table row")
    }
}
