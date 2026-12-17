//! The pool of names and icons a persona is taken from.

use super::custom;

/// The picture of a persona. A built-in one is drawn by the page from its shape and colour; a
/// custom one is an image file of the person's folder, served by the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Icon {
    Shape {
        shape: &'static str,
        color: &'static str,
    },
    File {
        file: String,
    },
}

/// One name and icon that can be given to an owner. `key` is what an assignment stores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolItem {
    pub key: String,
    /// Optional stable identifier from the person's `personas.json`, kept across file renames.
    /// Never set for the built-in set.
    pub id: Option<String>,
    pub name: String,
    pub name_en: String,
    /// How the person wants the agent to talk to them (first person, tone, personality), from
    /// their own `personas.json`. Never set for the built-in set.
    pub character: Option<String>,
    pub icon: Icon,
}

impl PoolItem {
    /// The key a task records this persona under, or `None` for a built-in item (built-in names
    /// are not recorded). Uses `id` when present so renaming the image file keeps its history;
    /// otherwise the pool `key` (`file:<name>`). Ids cannot contain `:`, so they never collide
    /// with `file:` keys.
    pub fn record_key(&self) -> Option<String> {
        if self.key.starts_with("builtin:") {
            return None;
        }
        Some(self.id.clone().unwrap_or_else(|| self.key.clone()))
    }
}

/// What a pool is made of right now. `error` is set when the person's folder is configured but
/// cannot be read: the pool is then empty, which is not the same as a pool with nothing left.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pool {
    pub items: Vec<PoolItem>,
    pub error: Option<String>,
    /// What was skipped inside a folder that could be read (an image that is too big, a name
    /// that is not a plain file name).
    pub warnings: Vec<String>,
}

pub const SHAPES: [&str; 5] = ["circle", "triangle", "square", "diamond", "hexagon"];
pub const COLORS: [&str; 10] = [
    "red", "orange", "yellow", "green", "teal", "blue", "indigo", "purple", "pink", "brown",
];

/// Everyday nouns that are not widely used as a given name, and are not a character, a train or
/// a brand either: a name an agent calls another by should not be taken for a person.
pub(super) const BUILT_IN: [(&str, &str); 50] = [
    ("どんぐり", "donguri"),
    ("つらら", "tsurara"),
    ("すずり", "suzuri"),
    ("やかん", "yakan"),
    ("ほうき", "houki"),
    ("ざぶとん", "zabuton"),
    ("ちりとり", "chiritori"),
    ("たわし", "tawashi"),
    ("しゃもじ", "shamoji"),
    ("おたま", "otama"),
    ("まないた", "manaita"),
    ("ふろしき", "furoshiki"),
    ("のれん", "noren"),
    ("ちょうちん", "chouchin"),
    ("かやぶき", "kayabuki"),
    ("かぼちゃ", "kabocha"),
    ("きんかん", "kinkan"),
    ("ごぼう", "gobou"),
    ("れんこん", "renkon"),
    ("ちくわ", "chikuwa"),
    ("やまいも", "yamaimo"),
    ("はまぐり", "hamaguri"),
    ("しじみ", "shijimi"),
    ("いわし", "iwashi"),
    ("さんま", "sanma"),
    ("かまぼこ", "kamaboko"),
    ("こんにゃく", "konnyaku"),
    ("ところてん", "tokoroten"),
    ("かみなり", "kaminari"),
    ("にわかあめ", "niwakaame"),
    ("あまだれ", "amadare"),
    ("しもばしら", "shimobashira"),
    ("すすき", "susuki"),
    ("いろり", "irori"),
    ("こたつ", "kotatsu"),
    ("ちゃぶだい", "chabudai"),
    ("ふすま", "fusuma"),
    ("びょうぶ", "byoubu"),
    ("すだれ", "sudare"),
    ("とうろう", "tourou"),
    ("かわら", "kawara"),
    ("かなづち", "kanazuchi"),
    ("のこぎり", "nokogiri"),
    ("ものさし", "monosashi"),
    ("ぶんちん", "bunchin"),
    ("ぞうきん", "zoukin"),
    ("てぬぐい", "tenugui"),
    ("いかだ", "ikada"),
    ("はしご", "hashigo"),
    ("すごろく", "sugoroku"),
];

pub(super) fn built_in() -> Vec<PoolItem> {
    BUILT_IN
        .iter()
        .enumerate()
        .map(|(n, (name, name_en))| PoolItem {
            key: format!("builtin:{n}"),
            id: None,
            name: (*name).to_string(),
            name_en: (*name_en).to_string(),
            character: None,
            icon: Icon::Shape {
                shape: SHAPES[n % SHAPES.len()],
                color: COLORS[n / SHAPES.len()],
            },
        })
        .collect()
}

/// The pool for the `personaDir` setting: the folder's images when one is set, else the built-in
/// fifty.
pub fn persona_pool(dir: Option<&str>) -> Pool {
    match dir.map(str::trim).filter(|dir| !dir.is_empty()) {
        None => Pool {
            items: built_in(),
            ..Pool::default()
        },
        Some(dir) => custom::load(&crate::infra::paths::expand_home(dir)),
    }
}
