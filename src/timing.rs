pub fn matches(script: &str, spoken: &str) -> bool {
    fn words(s: &str) -> Vec<String> {
        s.split(|c: char| {
            c.is_whitespace() || matches!(c, '।' | '॥' | ',' | '!' | '?' | '—' | '–' | '…')
        })
        .map(token)
        .filter(|x| !x.is_empty())
        .collect()
    }
    let a = words(script);
    let b = words(spoken);
    // Streaming transcripts occasionally join adjacent words or split compounds.
    // Require the entire normalized character stream, including its ending.
    if !a.is_empty() && a.concat() == b.concat() {
        return true;
    }
    if a.is_empty() || a.len().abs_diff(b.len()) > a.len() / 8 {
        return false;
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
    (rate, words.clamp(rate * 2 / 3, rate * 4 / 3))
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

// Overlap-add at locally matched waveform boundaries. Never remove the tail.
pub fn fit(bytes: Vec<u8>, ratio: f64) -> Vec<u8> {
    if bytes.len() < 5760 || !(0.95..=1.05).contains(&ratio) || (ratio - 1.).abs() < 0.001 {
        return bytes;
    }
    let input: Vec<f32> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|x| i16::from_le_bytes([x[0], x[1]]) as f32)
        .collect();
    let len = (input.len() as f64 * ratio).round() as usize;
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
    .replace(['\u{200c}', '\u{200d}'], "")
    .replace('’', "'")
    .replace('ड़', "ड़")
    .replace('ढ़', "ढ़")
    .replace('ज़', "ज़")
    .replace('फ़', "फ़")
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
    let a: Vec<_> = script.split_whitespace().collect();
    let b: Vec<_> = spoken
        .split_whitespace()
        .filter(|w| !token(w).is_empty())
        .collect();
    if b.is_empty() || b.len() > a.len() + 4 {
        return None;
    }
    let start = b.len().saturating_sub(4).max(1);
    let end = (b.len() + 4).min(a.len().saturating_sub(1));
    let n = (start..=end)
        .filter(|&n| token(a[n - 1]) == token(b[b.len() - 1]) && matches(&a[..n].join(" "), spoken))
        .min_by_key(|n| n.abs_diff(b.len()))?;
    Some(a[n..].join(" "))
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
}

// Compensate for writers that consistently undershoot the requested word count.
// Keep the measured narration rate separate from this text-only adjustment.
pub fn writer_budget(target: i64, history: &[(String, i64)], base: i64) -> i64 {
    if history.is_empty() {
        return target;
    }
    let recent = history.iter().rev().take(3);
    let mut count = 0;
    let mut total = 0;
    for (script, _) in recent {
        total += script.split_whitespace().count() as i64;
        count += 1
    }
    let typical = (total / count).max(1);
    (target * base / typical).clamp(target, target * 5 / 4)
}
#[test]
fn bounded_writer_budget() {
    assert_eq!(writer_budget(160, &[], 160), 160);
    assert_eq!(writer_budget(160, &[("short ".repeat(90), 0)], 160), 200);
    assert_eq!(writer_budget(160, &[("long ".repeat(230), 0)], 160), 160);
}
