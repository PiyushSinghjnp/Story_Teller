// Token positions point just past the original whitespace-delimited
// word, even when the transcript spells out a date in several words.
struct Transcript {
    words: Vec<String>,
    ends: Vec<usize>,
}

fn decimal(w: &str) -> bool {
    !w.is_empty() && w.bytes().all(|c| c.is_ascii_digit())
}

impl Transcript {
    fn read(s: &str) -> Self {
        let mut words = Vec::new();
        let mut ends = Vec::new();
        for (i, raw) in s.split_whitespace().enumerate() {
            let mut push = |word: String| {
                if !word.is_empty() {
                    words.push(word);
                    ends.push(i + 1);
                }
            };
            // A comma inside a grouped quantity is different from a
            // pause between words. Never discard decimal points.
            if raw.contains(',') {
                let clean = token(raw);
                let groups = clean.split(',').collect::<Vec<_>>();
                if groups.len() > 1
                    && groups[0].len() <= 3
                    && groups.last().is_some_and(|g| g.len() == 3)
                    && groups.iter().all(|g| decimal(g))
                    && groups[1..groups.len() - 1]
                        .iter()
                        .all(|g| matches!(g.len(), 2 | 3))
                {
                    push(groups.concat());
                    continue;
                }
            }
            for part in raw.split(['।', '॥', ',', '!', '?', '—', '–', '…']) {
                push(token(part));
            }
        }
        Self { words, ends }
    }

    fn fold_numbers(&mut self, digits: &std::collections::HashSet<String>) {
        let mut i = 0;
        let mut written = 0;
        while i < self.words.len() {
            let n = if let Some((value, n)) = crate::hindi::quantity(&self.words[i..])
                && digits.contains(&value.to_string())
            {
                self.words[i] = value.to_string();
                n
            } else {
                1
            };
            self.words.swap(i, written);
            i += n;
            self.ends[written] = self.ends[i - 1];
            written += 1;
        }
        self.words.truncate(written);
        self.ends.truncate(written);
    }
}

fn comparison(script: &str, spoken: &str) -> (Transcript, Transcript, bool) {
    let mut a = Transcript::read(script);
    let mut b = Transcript::read(spoken);
    let hindi = script
        .chars()
        .chain(spoken.chars())
        .any(|c| ('\u{0900}'..='\u{096f}').contains(&c));
    let mut numeric = false;
    if hindi {
        let digits = a
            .words
            .iter()
            .chain(&b.words)
            .filter(|s| decimal(s))
            .cloned()
            .collect::<std::collections::HashSet<_>>();
        if !digits.is_empty() {
            a.fold_numbers(&digits);
            b.fold_numbers(&digits);
            numeric = true;
        }
    }
    (a, b, numeric)
}

pub fn matches(script: &str, spoken: &str) -> bool {
    let (a, b, numeric) = comparison(script, spoken);
    match_words(&a.words, &b.words, numeric)
}

fn match_words(a: &[String], b: &[String], numeric: bool) -> bool {
    // The spelling allowance must never turn one year or count into another.
    if numeric
        && a.iter()
            .filter(|w| decimal(w))
            .ne(b.iter().filter(|w| decimal(w)))
    {
        return false;
    }
    // Streaming transcripts occasionally join adjacent words or split compounds.
    // Require the entire normalized character stream, including its ending.
    if !a.is_empty() && a.concat() == b.concat() {
        return true;
    }
    if a.is_empty() || a.len().abs_diff(b.len()) > a.len() / 8 {
        return false;
    }

    if a.len() <= 12 {
        // A single spelling variation, never a missing word or a tiny prefix.
        let mut diff = a.iter().zip(b).filter(|(x, y)| x != y);
        if a.len() != b.len() {
            return false;
        }
        let Some((x, y)) = diff.next() else {
            return false;
        };
        let (mut x, mut y) = (x.chars().collect::<Vec<_>>(), y.chars().collect::<Vec<_>>());
        if diff.next().is_some() || x.len().min(y.len()) < 3 {
            return false;
        }
        if x.len() < y.len() {
            std::mem::swap(&mut x, &mut y)
        }
        let i = x.iter().zip(&y).take_while(|(l, r)| l == r).count();
        return x.len() - y.len() <= 1 && x[i + 1..] == y[i + usize::from(x.len() == y.len())..];
    }
    if a.last() != b.last() || a.len() > 1500 || b.len() > 1500 {
        return false;
    }
    // Banded edit distance allows isolated ASR substitutions without losing
    // alignment at repeated words. Reject longer holes even in long readings.
    let limit = (a.len() * 8 / 100).min(32);
    if a.len().abs_diff(b.len()) > limit || limit == 0 {
        return false;
    }
    let mut prev: Vec<_> = (0..=b.len()).map(|i| (i, i, i)).collect();
    let mut row = prev.clone();
    for (i, x) in a.iter().enumerate() {
        let start = (i + 1).saturating_sub(limit).max(1);
        let end = (i + 1 + limit).min(b.len());
        row[start - 1] = if start == 1 {
            (i + 1, i + 1, i + 1)
        } else {
            (limit + 1, 0, 0)
        };
        for j in start..=end {
            let edit =
                |(cost, gap, worst): (usize, usize, usize)| (cost + 1, gap + 1, worst.max(gap + 1));
            let diag = if x == &b[j - 1] {
                (prev[j - 1].0, 0, prev[j - 1].2)
            } else {
                edit(prev[j - 1])
            };
            row[j] = diag.min(edit(row[j - 1])).min(edit(prev[j]));
        }
        if end < b.len() {
            row[end + 1] = (limit + 1, 0, 0);
        }
        std::mem::swap(&mut prev, &mut row);
    }
    let (errors, _, worst) = prev[b.len()];
    errors <= limit && worst <= 2
}

// WPM is a speaking target, not a playback speed multiplier.
pub fn initial(language: &str, style: &str, pace: &str, minutes: i64) -> i64 {
    let base = match language {
        // Start below the measured Hindi rate, then use the actual generated samples.
        "Hindi" => 170,
        "Hinglish" => 125,
        "English" => 142,
        _ => 125,
    };
    let tone = match style {
        "Bedtime" => -14,
        "Kathavachak" => -7,
        "Suspense" => -6,
        "Documentary" => 4,
        _ => 0,
    };
    let duration = match minutes {
        1..=3 => 5,
        40.. => -4,
        _ => 0,
    };
    (base
        + tone
        + duration
        + match pace {
            "slow" => -20,
            "brisk" => 20,
            _ => 0,
        })
    .clamp(82, 175)
}
// Start with one minute of prior weight. A single unusually fast or slow
// sample should only partly influence the next story.
pub fn manuscript_rate(base: i64, words: i64, samples: i64) -> i64 {
    const MINUTE: i64 = 24_000 * 60;
    let estimate = (words + base) * MINUTE / (samples + MINUTE);
    estimate.clamp((base * 9 / 10).max(70), (base * 11 / 10).min(200))
}

#[test]
fn manuscript_calibration_is_bounded() {
    assert_eq!(manuscript_rate(170, 0, 0), 170);
    assert_eq!(manuscript_rate(170, 190, 1440000), 180);
    assert_eq!(manuscript_rate(196, 210, 1440000), 200);
    assert_eq!(manuscript_rate(165, 70, 1440000), 148);
}

// Adjust delivery speed from measured prior audio without rewriting the manuscript.
pub fn reading_rate(base: i64, words: i64, seconds: f64) -> i64 {
    let wanted = (words as f64 * 60.0 / seconds.max(1.0)).round() as i64;
    wanted.clamp((base * 85 / 100).max(70), (base * 115 / 100).max(70))
}

#[test]
fn manuscript_pacing_tracks_remaining_time() {
    assert_eq!(reading_rate(175, 160, 60.), 160);
    assert_eq!(reading_rate(160, 160, 65.), 148);
    assert_eq!(reading_rate(160, 160, 85.), 136);
    assert_eq!(reading_rate(160, 160, -1.), 184);
}

pub fn pace(minutes: i64, base: i64, prior: &[(String, i64)]) -> (i64, i64) {
    const PER_MINUTE: i64 = 24_000 * 60;
    let (mut measured, mut spoken, mut pending) = (0, 0, 0);
    for (text, samples) in prior {
        let words = text.split_whitespace().count() as i64;
        if *samples > 0 {
            measured += samples;
            spoken += words
        } else {
            pending += words
        }
    }
    // Use a one-minute prior to keep a single odd rendering from destabilizing the rest.
    let rate = ((spoken + base) * PER_MINUTE / (measured + PER_MINUTE)).clamp(80, 205);
    let remaining = (minutes - prior.len() as i64).max(1);
    let words = ((minutes * PER_MINUTE - measured) * rate / PER_MINUTE - pending) / remaining;
    // When several accepted sections ran short, allow up to two minutes
    // per remaining slot. Stay below the 177-second PCM ceiling with
    // headroom for natural pauses and variations in speaking speed.
    let ceiling = if measured > 0 && minutes >= 4 {
        (rate * 2).min(340)
    } else {
        rate * 4 / 3
    };
    (rate, words.clamp(rate * 2 / 3, ceiling))
}
#[test]
fn pacing_accounts_for_unrendered_sections() {
    let text = |n| "word ".repeat(n);
    assert_eq!(pace(20, 120, &[(text(120), 0), (text(120), 0)]), (120, 120));
    assert_eq!(
        pace(3, 120, &[(text(120), 1440000), (text(90), 0)]),
        (120, 150)
    );
    assert!(pace(20, 120, &[(text(100), 1440000)]).0 < 120);
    assert!(initial("Hindi", "Bedtime", "slow", 40) < initial("Hindi", "Audiobook", "natural", 2));
}

// This is a duration multiplier, not a playback speed. Live can read
// considerably faster than the requested pace. Allow a measured recording
// to play at up to 1/6 below its original speed without adding silence.
const MIN_DURATION_RATIO: f64 = 0.90;
const MAX_DURATION_RATIO: f64 = 1.20;

pub fn continuous_ratio(requested: f64) -> f64 {
    requested.clamp(MIN_DURATION_RATIO, MAX_DURATION_RATIO)
}

pub fn fitted_samples(samples: usize, ratio: f64) -> usize {
    if samples < 2880 || !(MIN_DURATION_RATIO..=MAX_DURATION_RATIO).contains(&ratio) {
        samples
    } else {
        (samples as f64 * ratio).round() as usize
    }
}

// Overlap-add at locally matched waveform boundaries. Never remove the tail.
pub fn fit(bytes: Vec<u8>, ratio: f64) -> Vec<u8> {
    let len = fitted_samples(bytes.len() / 2, ratio);
    if len == bytes.len() / 2 {
        return bytes;
    }
    let input: Vec<f32> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|x| i16::from_le_bytes([x[0], x[1]]) as f32)
        .collect();
    let mut out = vec![0f32; len];
    let block = 960usize;
    let overlap = 480usize;
    out[..block].copy_from_slice(&input[..block]);
    let mut pos = overlap;
    loop {
        let final_block = pos + block >= len;
        if final_block {
            pos = len - block
        }
        let aim = ((pos as f64 / ratio).round() as usize).min(input.len() - block);
        let mut src = if final_block {
            input.len() - block
        } else {
            aim
        };
        if !final_block {
            let mut best = f32::INFINITY;
            for k in (aim.saturating_sub(150)..=(aim + 150).min(input.len() - block)).step_by(3) {
                let score = (0..overlap)
                    .step_by(6)
                    .map(|i| (out[pos + i] - input[k + i]).powi(2))
                    .sum::<f32>();
                if score < best {
                    src = k;
                    best = score
                }
            }
        }
        for i in 0..overlap {
            let mix = i as f32 / overlap as f32;
            out[pos + i] += mix * (input[src + i] - out[pos + i])
        }
        out[pos + overlap..pos + block].copy_from_slice(&input[src + overlap..src + block]);
        if final_block {
            break;
        }
        pos += overlap
    }
    out.into_iter()
        .flat_map(|x| (x.round() as i16).to_le_bytes())
        .collect()
}

// Return a continuation only when the transcript ends on a matched word.
// Resolve small punctuation/spacing differences without dropping Devanagari marks.
fn token(word: &str) -> String {
    word.trim_matches(|c: char| {
        !c.is_alphanumeric() && !('\u{0900}'..='\u{097f}').contains(&c) || matches!(c, '।' | '॥')
    })
    .to_lowercase()
    .chars()
    .map(|c| match c {
        '०'..='९' => char::from(b'0' + (c as u32 - '०' as u32) as u8),
        _ => c,
    })
    .collect::<String>()
    .replace(['\u{200c}', '\u{200d}'], "")
    .replace('’', "'")
    .replace('ड़', "ड़")
    .replace('ढ़', "ढ़")
    .replace('ज़', "ज़")
    .replace('फ़', "फ़")
}
#[test]
fn spoken_hindi_dates_keep_their_value_and_the_original_suffix() {
    let script = "उन्होंने प्रयास जारी रखा। उन्होंने राजनीतिक क्षेत्र में काम जारी रखा। सन् 1834 में लिंकन इलिनोइस राज्य विधानसभा के लिए चुने गए। उन्होंने चुनाव जीता और सदस्य बने।";
    let speech = script.replace("1834", "अठारह सौ चौंतीस");
    assert!(matches("वर्ष 1865 में", "वर्ष अट्ठारह सौ पैंसठ में"));
    assert!(matches("वर्ष 1863 में", "वर्ष अट्ठारह सौ तिरेसठ में"));
    assert!(matches("वर्ष 1865 में", "वर्ष 18 सौ 65 में"));
    assert!(matches(
        "उन्होंने 75,000 सैनिक बुलाए।",
        "उन्होंने 75 हज़ार सैनिक बुलाए।"
    ));
    assert!(!matches("वर्ष 1865 में", "वर्ष अट्ठारह सौ छियासठ में"));
    assert!(matches(script, &speech));
    assert!(matches(&speech, script));
    assert!(!matches(script, &speech.replace("चौंतीस", "पैंतीस")));
    assert!(!matches(script, &script.replace("1834", "1835")));
    assert!(matches("वर्ष १८३४ था।", "वर्ष एक हज़ार आठ सौ चौंतीस था।"));
    assert!(matches(
        "उन्होंने 75,000 सैनिक बुलाए।",
        "उन्होंने पचहत्तर हज़ार सैनिक बुलाए।"
    ));
    assert!(matches("कुल 160 एकड़ जमीन", "कुल एक सौ साठ एकड़ जमीन"));
    assert!(!matches("कुल 160 एकड़ जमीन", "कुल एक सौ दस एकड़ जमीन"));
    let whole = format!("{script} {script} {script} फिर 1842 में उनकी शादी हुई।");
    let prefix = format!("{speech} {speech} {speech}");
    assert_eq!(
        remaining(&whole, &prefix).as_deref(),
        Some("फिर 1842 में उनकी शादी हुई।")
    );
    assert_eq!(
        remaining("सन् 1834 में वे वहाँ गए।", "सन् अठारह सौ चौंतीस").as_deref(),
        Some("में वे वहाँ गए।")
    );
    assert_eq!(
        remaining("सन् अठारह सौ चौंतीस में वे वहाँ गए।", "सन् 1834").as_deref(),
        Some("में वे वहाँ गए।")
    );
    assert!(!matches(&whole, &prefix));
    assert!(!matches("वह 1834 में लौटे।", "वह 1834 में"));
}

#[test]
fn transcription_alignment() {
    assert!(matches("मीरा गई।फिर लौटी।", "मीरा गई फिर लौटी"));
    assert!(matches("मंदिर के बाहर वे पहुँचे।", "मंदिरके बाहर वे पहुँचे"));
    assert!(!matches("मंदिर के बाहर वे पहुँचे।", "मंदिरके बाहर वे"));
    assert!(matches("वह पहाड़ पर गई", "वह पहाड़ पर गई"));
    let prefix = "one two three four five six seven eight nine ten ".repeat(6);
    assert!(!matches(
        &format!("{prefix}he came home again"),
        &format!("{prefix}again")
    ));
    assert!(!matches(&format!("{prefix}ending"), &prefix));
    assert!(matches(
        &format!("{prefix}gray bird"),
        &format!("{prefix}grey bird")
    ));
}
// Transcript fragments can end inside the next word. Accept a unique
// multi-word anchor after a minor transcription difference. Never locate a
// repeated line by its last word alone.
pub fn continuation(script: &str, spoken: &str) -> Option<String> {
    if matches(script, spoken) {
        return Some(String::new());
    }
    if let Some(rest) = remaining(script, spoken) {
        return Some(rest);
    }
    let raw: Vec<_> = script.split_whitespace().collect();
    let a: Vec<_> = raw.iter().map(|x| token(x)).collect();
    let b: Vec<_> = spoken
        .split_whitespace()
        .map(token)
        .filter(|x| !x.is_empty())
        .collect();
    for drop_last in 0..=1 {
        let n = b.len().saturating_sub(drop_last);
        if n < 4 {
            continue;
        }
        let mut hits = a
            .windows(4)
            .enumerate()
            .filter(|(i, w)| (*i + 4).abs_diff(n) <= 4 && *w == &b[n - 4..n]);
        if let Some((i, _)) = hits.next()
            && hits.next().is_none()
        {
            let end = i + 4;
            if drop_last == 1 && !a.get(end).is_some_and(|w| w.starts_with(&b[n])) {
                continue;
            }
            return Some(raw[end..].join(" "));
        }
    }
    None
}
pub fn remaining(script: &str, spoken: &str) -> Option<String> {
    let (a, b, numeric) = comparison(script, spoken);
    let spoken = &b.words;
    if spoken.is_empty() || spoken.len() > a.words.len() + 4 {
        return None;
    }
    let start = spoken.len().saturating_sub(4).max(1);
    let end = (spoken.len() + 4).min(a.words.len().saturating_sub(1));
    let n = (start..=end)
        .filter(|&n| {
            a.ends[n - 1] != a.ends[n]
                && a.words[n - 1] == spoken[spoken.len() - 1]
                && match_words(&a.words[..n], spoken, numeric)
        })
        .min_by_key(|n| n.abs_diff(spoken.len()))?;
    Some(
        script
            .split_whitespace()
            .skip(a.ends[n - 1])
            .collect::<Vec<_>>()
            .join(" "),
    )
}
#[test]
fn hindi_progress() {
    assert_eq!(
        remaining("मीरा झील पर गई। फिर लौटी।", "मीरा झील पर गई").unwrap(),
        "फिर लौटी।"
    );
    assert!(remaining("मीरा झील पर गई", "मीरा पहाड़").is_none());
    assert!(remaining("मीरा झील पर गई", "मीरा झील पर गई").is_none());
    assert!(!matches("कला", "कल"));
    assert!(matches("the final scene", "the final sceme"));
    assert!(!matches("the final scene", "the final"));
    assert!(!matches("wrong", "right"));
}
#[test]
fn twenty_minute_budget_adjusts_to_measured_voice() {
    for actual_rate in [125, 150, 175, 195] {
        let mut parts: Vec<(String, i64)> = vec![];
        for i in 0..20 {
            // Writer stays two passages ahead. Include a short opening and
            // alternating length errors from the writer.
            if i >= 2 {
                let (text, samples) = &mut parts[i - 2];
                *samples = text.split_whitespace().count() as i64 * 1440000 / actual_rate;
            }
            let (_, budget) = pace(20, 170, &parts);
            let len = if i == 0 {
                65
            } else {
                budget * if i % 2 == 0 { 91 } else { 109 } / 100
            };
            parts.push(("word ".repeat(len as usize), 0));
        }
        let words = parts
            .iter()
            .map(|p| p.0.split_whitespace().count() as i64)
            .sum::<i64>();
        let seconds = words * 60 / actual_rate;
        println!("20-minute simulation at {actual_rate} wpm: {seconds}s");
        assert!((1140..=1260).contains(&seconds));
    }
}

#[test]
fn bounded_duration_fit_keeps_pitch_and_final_sample() {
    let source: Vec<u8> = (0..48000)
        .flat_map(|i| {
            ((i as f64 * 220. * std::f64::consts::TAU / 24000.)
                .sin()
                .mul_add(14000., 0.) as i16)
                .to_le_bytes()
        })
        .collect();
    for ratio in [
        continuous_ratio(0.6),
        0.9995,
        1.,
        1.0005,
        continuous_ratio(1.4),
    ] {
        let output = fit(source.clone(), ratio);
        assert_eq!(output.len(), 2 * fitted_samples(48000, ratio));
        assert_eq!(&output[output.len() - 2..], &source[source.len() - 2..]);
        let wave: Vec<i16> = output
            .as_chunks::<2>()
            .0
            .iter()
            .map(|v| i16::from_le_bytes(*v))
            .collect();
        let cycles = wave.windows(2).filter(|w| w[0] <= 0 && w[1] > 0).count();
        let frequency = cycles as f64 * 24000. / wave.len() as f64;
        assert!(
            (frequency - 220.).abs() < 3.,
            "{frequency} at ratio {ratio}"
        );
    }
    assert_eq!(fitted_samples(2800, 1.1), 2800);
    assert_eq!(fitted_samples(48000, 1.1), 52800);
    assert_eq!(fitted_samples(48000, 1.21), 48000);
    assert_eq!(fitted_samples(48000, f64::NAN), 48000);
    assert_eq!(continuous_ratio(1.4), 1.2);
    assert_eq!(continuous_ratio(0.6), 0.9);
}
