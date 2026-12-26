pub fn matches(script: &str, spoken: &str) -> bool {
    fn words(s: &str) -> Vec<String> {
        s.split_whitespace()
            .map(|w| {
                w.trim_matches(|c: char| !c.is_alphanumeric())
                    .to_lowercase()
            })
            .filter(|x| !x.is_empty())
            .collect()
    }
    let a = words(script);
    let b = words(spoken);
    if a.is_empty() || a.len().abs_diff(b.len()) > a.len() / 8 {
        return false;
    }
    let mut i = 0;
    let mut count = 0;
    for x in &a {
        if let Some(k) = b[i..].iter().take(5).position(|y| x == y) {
            count += 1;
            i += k + 1
        }
    }
    count * 100 >= a.len() * 92 && a.last() == b.last()
}

// WPM is a speaking target, not a playback speed multiplier.
pub fn initial(language: &str, style: &str, pace: &str, minutes: i64) -> i64 {
    let base = match language {
        "Hindi" => 118,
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
    let rate = ((spoken + base) * PER_MINUTE / (measured + PER_MINUTE)).clamp(80, 180);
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
    assert!(
        initial("Hindi", "Bedtime", "slow", 40) < initial("English", "Audiobook", "natural", 2)
    );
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
