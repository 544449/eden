//! GWToolbox's `TextUtils::RemoveDiacritics`
//! (`Utils/TextUtils.cpp` 10–63, 501–518): a unit at or above `0x7f`
//! listed under a letter becomes that letter; the map is built row by row,
//! so a unit listed twice takes the later row's letter.
//!
//! Source: table transcribed from GWToolbox++ `TextUtils.cpp`
//! (`origin/dev` `090f4ef59`).

/// `diacritics`: each row's letter and the characters it stands for.
const ROWS: [(char, &str); 52] = [
    (
        'A',
        "\u{41}\u{410}\u{24b6}\u{ff21}\u{c0}\u{c1}\u{c2}\u{1ea6}\u{1ea4}\u{1eaa}\u{1ea8}\u{c3}\u{100}\u{102}\u{1eb0}\u{1eae}\u{1eb4}\u{1eb2}\u{226}\u{1e0}\u{c4}\u{1de}\u{1ea2}\u{c5}\u{1fa}\u{1cd}\u{200}\u{202}\u{1ea0}\u{1eac}\u{1eb6}\u{1e00}\u{104}\u{23a}\u{2c6f}",
    ),
    (
        'B',
        "\u{df}\u{412}\u{42}\u{24b7}\u{ff22}\u{1e02}\u{1e04}\u{1e06}\u{243}\u{182}\u{181}",
    ),
    (
        'C',
        "\u{421}\u{43}\u{24b8}\u{ff23}\u{106}\u{108}\u{10a}\u{10c}\u{c7}\u{1e08}\u{187}\u{23b}\u{a73e}",
    ),
    (
        'D',
        "\u{44}\u{24b9}\u{ff24}\u{1e0a}\u{10e}\u{1e0c}\u{1e10}\u{1e12}\u{1e0e}\u{110}\u{18b}\u{18a}\u{189}\u{a779}\u{d0}",
    ),
    (
        'E',
        "\u{401}\u{45}\u{24ba}\u{ff25}\u{c8}\u{c9}\u{ca}\u{1ec0}\u{1ebe}\u{1ec4}\u{1ec2}\u{1ebc}\u{112}\u{1e14}\u{1e16}\u{114}\u{116}\u{cb}\u{1eba}\u{11a}\u{204}\u{206}\u{1eb8}\u{1ec6}\u{228}\u{1e1c}\u{118}\u{1e18}\u{1e1a}\u{190}\u{18e}",
    ),
    ('F', "\u{46}\u{24bb}\u{ff26}\u{1e1e}\u{191}\u{a77b}"),
    (
        'G',
        "\u{47}\u{24bc}\u{ff27}\u{1f4}\u{11c}\u{1e20}\u{11e}\u{120}\u{1e6}\u{122}\u{1e4}\u{193}\u{a7a0}\u{a77d}\u{a77e}",
    ),
    (
        'H',
        "\u{48}\u{24bd}\u{ff28}\u{124}\u{1e22}\u{1e26}\u{21e}\u{1e24}\u{1e28}\u{1e2a}\u{126}\u{2c67}\u{2c75}\u{a78d}",
    ),
    (
        'I',
        "\u{49}\u{24be}\u{ff29}\u{cc}\u{cd}\u{ce}\u{128}\u{12a}\u{12c}\u{130}\u{cf}\u{1e2e}\u{1ec8}\u{1cf}\u{208}\u{20a}\u{1eca}\u{12e}\u{1e2c}\u{197}",
    ),
    ('J', "\u{4a}\u{24bf}\u{ff2a}\u{134}\u{248}"),
    (
        'K',
        "\u{41a}\u{4b}\u{24c0}\u{ff2b}\u{1e30}\u{1e8}\u{1e32}\u{136}\u{1e34}\u{198}\u{2c69}\u{a740}\u{a742}\u{a744}\u{a7a2}",
    ),
    (
        'L',
        "\u{4c}\u{24c1}\u{ff2c}\u{13f}\u{139}\u{13d}\u{1e36}\u{1e38}\u{13b}\u{1e3c}\u{1e3a}\u{141}\u{23d}\u{2c62}\u{2c60}\u{a748}\u{a746}\u{a780}",
    ),
    (
        'M',
        "\u{41c}\u{4d}\u{24c2}\u{ff2d}\u{1e3e}\u{1e40}\u{1e42}\u{2c6e}\u{19c}",
    ),
    (
        'N',
        "\u{4e}\u{24c3}\u{ff2e}\u{1f8}\u{143}\u{d1}\u{1e44}\u{147}\u{1e46}\u{145}\u{1e4a}\u{1e48}\u{220}\u{19d}\u{a790}\u{a7a4}",
    ),
    (
        'O',
        "\u{4f}\u{24c4}\u{ff2f}\u{d2}\u{d3}\u{d4}\u{1ed2}\u{1ed0}\u{1ed6}\u{1ed4}\u{d5}\u{1e4c}\u{22c}\u{1e4e}\u{14c}\u{1e50}\u{1e52}\u{14e}\u{22e}\u{230}\u{d6}\u{22a}\u{1ece}\u{150}\u{1d1}\u{20c}\u{20e}\u{1a0}\u{1edc}\u{1eda}\u{1ee0}\u{1ede}\u{1ee2}\u{1ecc}\u{1ed8}\u{1ea}\u{1ec}\u{d8}\u{1fe}\u{186}\u{19f}\u{a74a}\u{a74c}",
    ),
    (
        'P',
        "\u{50}\u{24c5}\u{ff30}\u{1e54}\u{1e56}\u{1a4}\u{2c63}\u{a750}\u{a752}\u{a754}",
    ),
    ('Q', "\u{51}\u{24c6}\u{ff31}\u{a756}\u{a758}\u{24a}"),
    (
        'R',
        "\u{52}\u{24c7}\u{ff32}\u{154}\u{1e58}\u{158}\u{210}\u{212}\u{1e5a}\u{1e5c}\u{156}\u{1e5e}\u{24c}\u{2c64}\u{a75a}\u{a7a6}\u{a782}",
    ),
    (
        'S',
        "\u{53}\u{24c8}\u{ff33}\u{1e9e}\u{15a}\u{1e64}\u{15c}\u{1e60}\u{160}\u{1e66}\u{1e62}\u{1e68}\u{218}\u{15e}\u{2c7e}\u{a7a8}\u{a784}",
    ),
    (
        'T',
        "\u{54}\u{422}\u{24c9}\u{ff34}\u{1e6a}\u{164}\u{1e6c}\u{21a}\u{162}\u{1e70}\u{1e6e}\u{166}\u{1ac}\u{1ae}\u{23e}\u{a786}",
    ),
    (
        'U',
        "\u{55}\u{24ca}\u{ff35}\u{d9}\u{da}\u{db}\u{168}\u{1e78}\u{16a}\u{1e7a}\u{16c}\u{dc}\u{1db}\u{1d7}\u{1d5}\u{1d9}\u{1ee6}\u{16e}\u{170}\u{1d3}\u{214}\u{216}\u{1af}\u{1eea}\u{1ee8}\u{1eee}\u{1eec}\u{1ef0}\u{1ee4}\u{1e72}\u{172}\u{1e76}\u{1e74}\u{244}",
    ),
    (
        'V',
        "\u{56}\u{24cb}\u{ff36}\u{1e7c}\u{1e7e}\u{1b2}\u{a75e}\u{245}",
    ),
    (
        'W',
        "\u{57}\u{24cc}\u{ff37}\u{1e80}\u{1e82}\u{174}\u{1e86}\u{1e84}\u{1e88}\u{2c72}",
    ),
    ('X', "\u{58}\u{24cd}\u{ff38}\u{1e8a}\u{1e8c}"),
    (
        'Y',
        "\u{59}\u{24ce}\u{ff39}\u{1ef2}\u{dd}\u{176}\u{1ef8}\u{232}\u{1e8e}\u{178}\u{1ef6}\u{1ef4}\u{1b3}\u{24e}\u{1efe}",
    ),
    (
        'Z',
        "\u{5a}\u{24cf}\u{ff3a}\u{179}\u{1e90}\u{17b}\u{17d}\u{1e92}\u{1e94}\u{1b5}\u{224}\u{2c7f}\u{2c6b}\u{a762}",
    ),
    (
        'a',
        "\u{61}\u{24d0}\u{ff41}\u{1e9a}\u{e0}\u{e1}\u{e2}\u{1ea7}\u{1ea5}\u{1eab}\u{1ea9}\u{e3}\u{101}\u{103}\u{1eb1}\u{1eaf}\u{1eb5}\u{1eb3}\u{227}\u{1e1}\u{e4}\u{1df}\u{1ea3}\u{e5}\u{1fb}\u{1ce}\u{201}\u{203}\u{1ea1}\u{1ead}\u{1eb7}\u{1e01}\u{105}\u{2c65}\u{250}\u{3b1}",
    ),
    (
        'b',
        "\u{62}\u{24d1}\u{ff42}\u{1e03}\u{1e05}\u{1e07}\u{180}\u{183}\u{253}",
    ),
    (
        'c',
        "\u{63}\u{24d2}\u{ff43}\u{107}\u{109}\u{10b}\u{10d}\u{e7}\u{1e09}\u{188}\u{23c}\u{a73f}\u{2184}",
    ),
    (
        'd',
        "\u{64}\u{24d3}\u{ff44}\u{1e0b}\u{10f}\u{1e0d}\u{1e11}\u{1e13}\u{1e0f}\u{111}\u{18c}\u{256}\u{257}\u{a77a}",
    ),
    (
        'e',
        "\u{65}\u{24d4}\u{ff45}\u{e8}\u{e9}\u{ea}\u{1ec1}\u{1ebf}\u{1ec5}\u{1ec3}\u{1ebd}\u{113}\u{1e15}\u{1e17}\u{115}\u{117}\u{eb}\u{1ebb}\u{11b}\u{205}\u{207}\u{1eb9}\u{1ec7}\u{229}\u{1e1d}\u{119}\u{1e19}\u{1e1b}\u{247}\u{25b}\u{1dd}",
    ),
    ('f', "\u{66}\u{24d5}\u{ff46}\u{1e1f}\u{192}\u{a77c}"),
    (
        'g',
        "\u{67}\u{24d6}\u{ff47}\u{1f5}\u{11d}\u{1e21}\u{11f}\u{121}\u{1e7}\u{123}\u{1e5}\u{260}\u{a7a1}\u{1d79}\u{a77f}",
    ),
    (
        'h',
        "\u{68}\u{24d7}\u{ff48}\u{125}\u{1e23}\u{1e27}\u{21f}\u{1e25}\u{1e29}\u{1e2b}\u{1e96}\u{127}\u{2c68}\u{2c76}\u{265}",
    ),
    (
        'i',
        "\u{69}\u{24d8}\u{ff49}\u{ec}\u{ed}\u{ee}\u{129}\u{12b}\u{12d}\u{ef}\u{1e2f}\u{1ec9}\u{1d0}\u{209}\u{20b}\u{1ecb}\u{12f}\u{1e2d}\u{268}\u{131}",
    ),
    ('j', "\u{6a}\u{24d9}\u{ff4a}\u{135}\u{1f0}\u{249}"),
    (
        'k',
        "\u{6b}\u{24da}\u{ff4b}\u{1e31}\u{1e9}\u{1e33}\u{137}\u{1e35}\u{199}\u{2c6a}\u{a741}\u{a743}\u{a745}\u{a7a3}",
    ),
    (
        'l',
        "\u{6c}\u{24db}\u{ff4c}\u{140}\u{13a}\u{13e}\u{1e37}\u{1e39}\u{13c}\u{1e3d}\u{1e3b}\u{17f}\u{142}\u{19a}\u{26b}\u{2c61}\u{a749}\u{a781}\u{a747}",
    ),
    (
        'm',
        "\u{6d}\u{24dc}\u{ff4d}\u{1e3f}\u{1e41}\u{1e43}\u{271}\u{26f}\u{43c}",
    ),
    (
        'n',
        "\u{6e}\u{24dd}\u{ff4e}\u{1f9}\u{144}\u{f1}\u{1e45}\u{148}\u{1e47}\u{146}\u{1e4b}\u{1e49}\u{19e}\u{272}\u{149}\u{a791}\u{a7a5}",
    ),
    (
        'o',
        "\u{6f}\u{24de}\u{ff4f}\u{f2}\u{f3}\u{f4}\u{1ed3}\u{1ed1}\u{1ed7}\u{1ed5}\u{f5}\u{1e4d}\u{22d}\u{1e4f}\u{14d}\u{1e51}\u{1e53}\u{14f}\u{22f}\u{231}\u{f6}\u{22b}\u{1ecf}\u{151}\u{1d2}\u{20d}\u{20f}\u{1a1}\u{1edd}\u{1edb}\u{1ee1}\u{1edf}\u{1ee3}\u{1ecd}\u{1ed9}\u{1eb}\u{1ed}\u{f8}\u{1ff}\u{254}\u{a74b}\u{a74d}\u{275}",
    ),
    (
        'p',
        "\u{70}\u{24df}\u{ff50}\u{1e55}\u{1e57}\u{1a5}\u{1d7d}\u{a751}\u{a753}\u{a755}",
    ),
    ('q', "\u{71}\u{24e0}\u{ff51}\u{24b}\u{a757}\u{a759}"),
    (
        'r',
        "\u{72}\u{24e1}\u{ff52}\u{155}\u{1e59}\u{159}\u{211}\u{213}\u{1e5b}\u{1e5d}\u{157}\u{1e5f}\u{24d}\u{27d}\u{a75b}\u{a7a7}\u{a783}",
    ),
    (
        's',
        "\u{73}\u{24e2}\u{ff53}\u{15b}\u{1e65}\u{15d}\u{1e61}\u{161}\u{1e67}\u{1e63}\u{1e69}\u{219}\u{15f}\u{23f}\u{a7a9}\u{a785}\u{1e9b}",
    ),
    (
        't',
        "\u{3c4}\u{74}\u{24e3}\u{ff54}\u{1e6b}\u{1e97}\u{165}\u{1e6d}\u{21b}\u{163}\u{1e71}\u{1e6f}\u{167}\u{1ad}\u{288}\u{2c66}\u{a787}",
    ),
    (
        'u',
        "\u{75}\u{24e4}\u{ff55}\u{f9}\u{fa}\u{fb}\u{169}\u{1e79}\u{16b}\u{1e7b}\u{16d}\u{fc}\u{1dc}\u{1d8}\u{1d6}\u{1da}\u{1ee7}\u{16f}\u{171}\u{1d4}\u{215}\u{217}\u{1b0}\u{1eeb}\u{1ee9}\u{1eef}\u{1eed}\u{1ef1}\u{1ee5}\u{1e73}\u{173}\u{1e77}\u{1e75}\u{289}",
    ),
    (
        'v',
        "\u{76}\u{24e5}\u{ff56}\u{1e7d}\u{1e7f}\u{28b}\u{a75f}\u{28c}\u{3bd}",
    ),
    (
        'w',
        "\u{77}\u{24e6}\u{ff57}\u{1e81}\u{1e83}\u{175}\u{1e87}\u{1e85}\u{1e98}\u{1e89}\u{2c73}\u{3c9}",
    ),
    ('x', "\u{78}\u{24e7}\u{ff58}\u{1e8b}\u{1e8d}"),
    (
        'y',
        "\u{79}\u{24e8}\u{ff59}\u{1ef3}\u{fd}\u{177}\u{1ef9}\u{233}\u{1e8f}\u{ff}\u{1ef7}\u{1e99}\u{1ef5}\u{1b4}\u{24f}\u{1eff}\u{443}",
    ),
    (
        'z',
        "\u{7a}\u{24e9}\u{ff5a}\u{17a}\u{1e91}\u{17c}\u{17e}\u{1e93}\u{1e95}\u{1b6}\u{225}\u{240}\u{2c6c}\u{a763}",
    ),
];

/// `RemoveDiacritics(s)`.
#[must_use]
pub(crate) fn remove(s: &str) -> String {
    s.chars().map(fold).collect()
}

/// One character: below `0x7f` as it is, else the last row listing it.
fn fold(c: char) -> char {
    if u32::from(c) < 0x7f {
        return c;
    }
    ROWS.iter()
        .rev()
        .find(|(_, chars)| chars.contains(c))
        .map_or(c, |&(base, _)| base)
}
