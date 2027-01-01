//! Spoken Hindi quantities shared by the source checks and the Live transcript.
//! Keep the stored manuscript and the audio offsets in their original units.
const SMALL: [&str; 100] = [
    "शून्य",
    "एक",
    "दो",
    "तीन",
    "चार",
    "पाँच",
    "छह",
    "सात",
    "आठ",
    "नौ",
    "दस",
    "ग्यारह",
    "बारह",
    "तेरह",
    "चौदह",
    "पंद्रह",
    "सोलह",
    "सत्रह",
    "अठारह",
    "उन्नीस",
    "बीस",
    "इक्कीस",
    "बाईस",
    "तेईस",
    "चौबीस",
    "पच्चीस",
    "छब्बीस",
    "सत्ताईस",
    "अट्ठाईस",
    "उनतीस",
    "तीस",
    "इकतीस",
    "बत्तीस",
    "तैंतीस",
    "चौंतीस",
    "पैंतीस",
    "छत्तीस",
    "सैंतीस",
    "अड़तीस",
    "उनतालीस",
    "चालीस",
    "इकतालीस",
    "बयालीस",
    "तैंतालीस",
    "चवालीस",
    "पैंतालीस",
    "छियालीस",
    "सैंतालीस",
    "अड़तालीस",
    "उनचास",
    "पचास",
    "इक्यावन",
    "बावन",
    "तिरपन",
    "चौवन",
    "पचपन",
    "छप्पन",
    "सत्तावन",
    "अट्ठावन",
    "उनसठ",
    "साठ",
    "इकसठ",
    "बासठ",
    "तिरसठ",
    "चौंसठ",
    "पैंसठ",
    "छियासठ",
    "सड़सठ",
    "अड़सठ",
    "उनहत्तर",
    "सत्तर",
    "इकहत्तर",
    "बहत्तर",
    "तिहत्तर",
    "चौहत्तर",
    "पचहत्तर",
    "छिहत्तर",
    "सतहत्तर",
    "अठहत्तर",
    "उनासी",
    "अस्सी",
    "इक्यासी",
    "बयासी",
    "तिरासी",
    "चौरासी",
    "पचासी",
    "छियासी",
    "सत्तासी",
    "अट्ठासी",
    "नवासी",
    "नब्बे",
    "इक्यानवे",
    "बानवे",
    "तिरानवे",
    "चौरानवे",
    "पचानवे",
    "छियानवे",
    "सत्तानवे",
    "अट्ठानवे",
    "निन्यानवे",
];

pub(crate) fn small(word: &str) -> Option<u32> {
    let word = match word {
        "पांच" => "पाँच",
        "छः" => "छह",
        "पन्द्रह" => "पंद्रह",
        "अट्ठारह" => "अठारह",
        "तिरेसठ" => "तिरसठ",
        _ => word,
    };
    SMALL.iter().position(|&w| w == word).map(|i| i as u32)
}

// Parse whole words only. The caller also requires an explicit numeral
// for this exact value on one side of the comparison. In ordinary prose
// words such as दो can have an entirely different meaning.
pub(crate) fn quantity(words: &[String]) -> Option<(u32, usize)> {
    let number = |i: usize| {
        let word = words.get(i)?;
        small(word).or_else(|| {
            (word.len() <= 2 && !word.starts_with('0') && word.bytes().all(|c| c.is_ascii_digit()))
                .then(|| word.parse::<u32>().ok())
                .flatten()
        })
    };
    let first = number(0)?;
    let mut value = 0;
    let mut pos = 0;
    if first > 0 && matches!(words.get(1).map(String::as_str), Some("हजार" | "हज़ार"))
    {
        value = first * 1000;
        pos = 2;
    }
    if let Some(n) = number(pos)
        && (1..=if pos == 0 { 20 } else { 9 }).contains(&n)
        && words.get(pos + 1).is_some_and(|w| w == "सौ")
    {
        value += n * 100;
        pos += 2;
    }
    if let Some(units) = number(pos) {
        value += units;
        pos += 1;
    }
    Some((value, pos))
}
