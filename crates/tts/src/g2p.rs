use std::ops::Range;

use crate::lexicon::LexiconStore;
use crate::vocab::tokenize_ipa_str;

pub const MAX_KOKORO_PHONEME_TOKENS: usize = 510;

#[derive(Debug, Clone)]
pub struct WordG2pSpan {
    pub word: String,
    pub ipa: String,
    pub syllable_count: usize,
    pub token_range: Range<usize>,
}

#[derive(Debug, Clone)]
pub struct G2pResult {
    pub normalized_text: String,
    pub ipa: String,
    pub token_ids: Vec<i64>,
    pub words: Vec<WordG2pSpan>,
}

/// Normalize technical text (numbers, %, HTTP/2, v1.0, camelCase/snake_case when needed).
pub fn normalize_technical_text(input: &str, lex: &LexiconStore) -> String {
    let mut out_tokens = Vec::new();
    for raw in input.split_whitespace() {
        let (lead, core, mut trail) = split_punct(raw);
        if core.is_empty() {
            out_tokens.push(raw.to_string());
            continue;
        }

        let is_percent = trail.starts_with('%');
        if is_percent {
            trail = &trail[1..];
        }

        let lower = core.to_ascii_lowercase();
        if lex.lookup_tech(&lower).is_some() {
            let pct = if is_percent { " percent" } else { "" };
            out_tokens.push(format!("{lead}{core}{pct}{trail}"));
            continue;
        }

        // Handle slash-separated tokens like HTTP/2 or I/O
        if core.contains('/') {
            let parts: Vec<String> = core
                .split('/')
                .filter(|p| !p.is_empty())
                .map(|p| expand_token(p, lex))
                .collect();
            let pct = if is_percent { " percent" } else { "" };
            out_tokens.push(format!("{lead}{}{pct}{trail}", parts.join(" ")));
            continue;
        }

        let pct = if is_percent { " percent" } else { "" };
        out_tokens.push(format!("{lead}{}{pct}{trail}", expand_token(core, lex)));
    }
    out_tokens.join(" ")
}

fn expand_token(core: &str, lex: &LexiconStore) -> String {
    let lower = core.to_ascii_lowercase();
    if lex.lookup_tech(&lower).is_some() || lex.lookup_cmudict(&lower).is_some() {
        return core.to_string();
    }

    // Percentage e.g. 99.99%
    if let Some(num) = core.strip_suffix('%') {
        if let Some(words) = expand_decimal_or_int(num) {
            return format!("{words} percent");
        }
    }

    // Version e.g. v1.0 or v2.1
    if let Some(rest) = core.strip_prefix('v').or_else(|| core.strip_prefix('V')) {
        if rest.chars().next().is_some_and(|c| c.is_ascii_digit())
            && rest.chars().all(|c| c.is_ascii_digit() || c == '.')
        {
            if let Some(words) = expand_decimal_or_int(rest) {
                return format!("version {words}");
            }
        }
    }

    // Plain integer or decimal
    if core.chars().all(|c| c.is_ascii_digit() || c == '.') && core.chars().any(|c| c.is_ascii_digit()) {
        if let Some(words) = expand_decimal_or_int(core) {
            return words;
        }
    }

    // snake_case or kebab-case splitting
    if core.contains('_') {
        return core
            .split('_')
            .filter(|s| !s.is_empty())
            .map(|s| expand_token(s, lex))
            .collect::<Vec<_>>()
            .join(" ");
    }

    // camelCase splitting (e.g., camelCase -> camel Case)
    if core.chars().any(|c| c.is_ascii_lowercase()) && core.chars().any(|c| c.is_ascii_uppercase()) {
        let mut split = String::new();
        let chars: Vec<char> = core.chars().collect();
        for i in 0..chars.len() {
            if i > 0
                && chars[i].is_ascii_uppercase()
                && (chars[i - 1].is_ascii_lowercase()
                    || (i + 1 < chars.len() && chars[i + 1].is_ascii_lowercase()))
            {
                split.push(' ');
            }
            split.push(chars[i]);
        }
        if split.contains(' ') {
            return split;
        }
    }

    core.to_string()
}

fn expand_decimal_or_int(s: &str) -> Option<String> {
    if let Some((lhs, rhs)) = s.split_once('.') {
        let left = expand_integer_str(lhs)?;
        let right_digits: Vec<&str> = rhs.chars().map(digit_word).collect();
        if right_digits.is_empty() {
            return Some(left);
        }
        return Some(format!("{left} point {}", right_digits.join(" ")));
    }
    expand_integer_str(s)
}

fn expand_integer_str(s: &str) -> Option<String> {
    let n: u64 = s.parse().ok()?;
    Some(number_to_words(n))
}

fn digit_word(c: char) -> &'static str {
    match c {
        '0' => "zero",
        '1' => "one",
        '2' => "two",
        '3' => "three",
        '4' => "four",
        '5' => "five",
        '6' => "six",
        '7' => "seven",
        '8' => "eight",
        '9' => "nine",
        _ => "",
    }
}

fn number_to_words(n: u64) -> String {
    const ONES: [&str; 20] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
        "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 10] = [
        "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    if n < 20 {
        return ONES[n as usize].to_string();
    }
    if n < 100 {
        let t = (n / 10) as usize;
        let r = (n % 10) as usize;
        return if r == 0 {
            TENS[t].to_string()
        } else {
            format!("{} {}", TENS[t], ONES[r])
        };
    }
    if n < 1000 {
        let h = n / 100;
        let r = n % 100;
        return if r == 0 {
            format!("{} hundred", ONES[h as usize])
        } else {
            format!("{} hundred {}", ONES[h as usize], number_to_words(r))
        };
    }
    if n < 1_000_000 {
        let th = n / 1000;
        let r = n % 1000;
        return if r == 0 {
            format!("{} thousand", number_to_words(th))
        } else {
            format!("{} thousand {}", number_to_words(th), number_to_words(r))
        };
    }
    n.to_string()
}

pub fn split_punct(raw: &str) -> (&str, &str, &str) {
    let start = raw
        .find(|c: char| c.is_alphanumeric())
        .unwrap_or(raw.len());
    let end = raw
        .rfind(|c: char| c.is_alphanumeric())
        .map(|i| i + raw[i..].chars().next().map_or(1, char::len_utf8))
        .unwrap_or(start);
    if start >= end {
        (raw, "", "")
    } else {
        (&raw[..start], &raw[start..end], &raw[end..])
    }
}

/// Convert a single word to Kokoro IPA using precedence:
/// 1. tech_lexicon.toml
/// 2. embedded cmudict.bin
/// 3. Misaki-style rule-based morphological & grapheme fallback
pub fn word_to_ipa(word: &str, lex: &LexiconStore) -> String {
    let lower = word.to_ascii_lowercase();
    if let Some(ipa) = lex.lookup_tech(&lower) {
        return ipa.to_string();
    }
    if let Some(ipa) = lex.lookup_cmudict(&lower) {
        return ipa.to_string();
    }
    // Try stripping possessive 's
    if let Some(stem) = lower.strip_suffix("'s") {
        let base = word_to_ipa(stem, lex);
        return format!("{base}z");
    }
    // Try stripping regular hyphenated compounds
    if lower.contains('-') {
        let parts: Vec<String> = lower
            .split('-')
            .filter(|p| !p.is_empty())
            .map(|p| word_to_ipa(p, lex))
            .collect();
        return parts.join(" ");
    }
    rule_based_g2p(&lower, lex)
}

fn rule_based_g2p(word: &str, lex: &LexiconStore) -> String {
    // Morphological affix stripping fallback against cmudict/tech_lexicon
    for (suffix, suf_ipa) in [
        ("ation", "ˈeɪʃən"),
        ("tion", "ʃən"),
        ("sion", "ʒən"),
        ("ment", "mənt"),
        ("ness", "nəs"),
        ("able", "əbəl"),
        ("ible", "əbəl"),
        ("ing", "ɪŋ"),
        ("ly", "liː"),
        ("ed", "d"),
        ("es", "ɪz"),
        ("s", "s"),
    ] {
        if word.len() > suffix.len() + 2 {
            if let Some(stem) = word.strip_suffix(suffix) {
                if let Some(base) = lex.lookup_tech(stem).or_else(|| lex.lookup_cmudict(stem)) {
                    return format!("{base}{suf_ipa}");
                }
                // Handle dropped silent-e before -ing/-ed/-able (e.g., "cacheing", "parsable")
                let stem_e = format!("{stem}e");
                if let Some(base) = lex
                    .lookup_tech(&stem_e)
                    .or_else(|| lex.lookup_cmudict(&stem_e))
                {
                    return format!("{base}{suf_ipa}");
                }
            }
        }
    }

    // All-uppercase or consonant-only acronym -> spell letter names
    if word.len() <= 5
        && !word
            .chars()
            .any(|c| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y'))
    {
        return word.chars().map(letter_ipa).collect::<Vec<_>>().join("");
    }

    // Grapheme-to-phoneme LTS fallback
    let b = word.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        let rem = &word[i..];
        if rem.starts_with("tion") {
            out.push_str("ʃən");
            i += 4;
        } else if rem.starts_with("th") {
            out.push('θ');
            i += 2;
        } else if rem.starts_with("sh") {
            out.push('ʃ');
            i += 2;
        } else if rem.starts_with("ch") {
            out.push_str("tʃ");
            i += 2;
        } else if rem.starts_with("ph") {
            out.push('f');
            i += 2;
        } else if rem.starts_with("wh") {
            out.push('w');
            i += 2;
        } else if rem.starts_with("qu") {
            out.push_str("kw");
            i += 2;
        } else if rem.starts_with("ng") {
            out.push('ŋ');
            i += 2;
        } else if rem.starts_with("ck") {
            out.push('k');
            i += 2;
        } else if rem.starts_with("ee") || rem.starts_with("ea") {
            out.push_str("iː");
            i += 2;
        } else if rem.starts_with("oo") {
            out.push_str("uː");
            i += 2;
        } else if rem.starts_with("ai") || rem.starts_with("ay") {
            out.push_str("eɪ");
            i += 2;
        } else if rem.starts_with("oa") || rem.starts_with("ow") {
            out.push_str("oʊ");
            i += 2;
        } else if rem.starts_with("ou") {
            out.push_str("aʊ");
            i += 2;
        } else if rem.starts_with("er") || rem.starts_with("ir") || rem.starts_with("ur") {
            out.push('ɚ');
            i += 2;
        } else if rem.starts_with("ar") {
            out.push_str("ɑːɹ");
            i += 2;
        } else if rem.starts_with("or") {
            out.push_str("ɔːɹ");
            i += 2;
        } else {
            let ch = b[i] as char;
            // Silent trailing 'e'
            if ch == 'e' && i + 1 == b.len() && out.len() >= 2 {
                i += 1;
                continue;
            }
            let ph = match ch {
                'a' => "æ",
                'b' => "b",
                'c' => {
                    if b.get(i + 1).is_some_and(|&n| n == b'e' || n == b'i' || n == b'y') {
                        "s"
                    } else {
                        "k"
                    }
                }
                'd' => "d",
                'e' => "ɛ",
                'f' => "f",
                'g' => {
                    if b.get(i + 1).is_some_and(|&n| n == b'e' || n == b'i' || n == b'y') {
                        "dʒ"
                    } else {
                        "ɡ"
                    }
                }
                'h' => "h",
                'i' => "ɪ",
                'j' => "dʒ",
                'k' => "k",
                'l' => "l",
                'm' => "m",
                'n' => "n",
                'o' => "ɑ",
                'p' => "p",
                'q' => "k",
                'r' => "ɹ",
                's' => "s",
                't' => "t",
                'u' => "ʌ",
                'v' => "v",
                'w' => "w",
                'x' => "ks",
                'y' => if i == 0 { "j" } else { "iː" },
                'z' => "z",
                _ => "",
            };
            out.push_str(ph);
            i += 1;
        }
    }
    out
}

fn letter_ipa(c: char) -> &'static str {
    match c {
        'a' => "eɪ",
        'b' => "biː",
        'c' => "siː",
        'd' => "diː",
        'e' => "iː",
        'f' => "ɛf",
        'g' => "dʒiː",
        'h' => "eɪtʃ",
        'i' => "aɪ",
        'j' => "dʒeɪ",
        'k' => "keɪ",
        'l' => "ɛl",
        'm' => "ɛm",
        'n' => "ɛn",
        'o' => "oʊ",
        'p' => "piː",
        'q' => "kjuː",
        'r' => "ɑːɹ",
        's' => "ɛs",
        't' => "tiː",
        'u' => "juː",
        'v' => "viː",
        'w' => "ˈdʌbəljuː",
        'x' => "ɛks",
        'y' => "waɪ",
        'z' => "ziː",
        _ => "",
    }
}

pub fn estimate_syllables(ipa: &str) -> usize {
    let vowels = [
        'a', 'e', 'i', 'o', 'u', 'ɑ', 'ɐ', 'ɒ', 'æ', 'ɔ', 'ə', 'ɚ', 'ɛ', 'ɜ', 'ɨ', 'ɪ', 'ʊ', 'ʌ',
        'ᵻ',
    ];
    let mut count = 0;
    let mut prev_vowel = false;
    for ch in ipa.chars() {
        let is_v = vowels.contains(&ch);
        if is_v && !prev_vowel {
            count += 1;
        }
        prev_vowel = is_v;
    }
    count.max(1)
}

pub fn phonemize_sentence(text: &str, lex: &LexiconStore) -> G2pResult {
    let normalized = normalize_technical_text(text, lex);
    let mut full_ipa = String::new();
    let mut token_ids = Vec::new();
    let mut word_spans = Vec::new();

    for (idx, raw) in normalized.split_whitespace().enumerate() {
        if idx > 0 {
            full_ipa.push(' ');
            token_ids.push(16); // space
        }
        let (lead, core, trail) = split_punct(raw);
        for c in lead.chars() {
            if let Some(id) = crate::vocab::char_to_token_id(c) {
                full_ipa.push(c);
                token_ids.push(id);
            }
        }
        let start_tok = token_ids.len();
        let word_ipa = if core.is_empty() {
            String::new()
        } else {
            word_to_ipa(core, lex)
        };
        let mut word_toks = tokenize_ipa_str(&word_ipa);
        if word_toks.is_empty() && !core.is_empty() {
            // Fallback so empty tokens never collapse spans
            word_toks.push(83);
        }
        full_ipa.push_str(&word_ipa);
        token_ids.extend_from_slice(&word_toks);
        let end_tok = token_ids.len();

        for c in trail.chars() {
            if let Some(id) = crate::vocab::char_to_token_id(c) {
                full_ipa.push(c);
                token_ids.push(id);
            }
        }

        if !core.is_empty() {
            word_spans.push(WordG2pSpan {
                word: core.to_string(),
                ipa: word_ipa.clone(),
                syllable_count: estimate_syllables(&word_ipa),
                token_range: start_tok..end_tok,
            });
        }
    }

    G2pResult {
        normalized_text: normalized,
        ipa: full_ipa,
        token_ids,
        words: word_spans,
    }
}

/// Split long sentences (> 510 phoneme tokens) cleanly on clause boundaries (`.`, `;`, `,`).
pub fn split_for_kokoro_chunks(text: &str, lex: &LexiconStore) -> Vec<G2pResult> {
    let full = phonemize_sentence(text, lex);
    if full.token_ids.len() <= MAX_KOKORO_PHONEME_TOKENS {
        return vec![full];
    }

    let mut chunks = Vec::new();
    let mut current = String::new();
    for piece in text.split_inclusive(['.', ';', ',', '!', '?']) {
        let candidate = if current.is_empty() {
            piece.trim().to_string()
        } else {
            format!("{} {}", current, piece.trim())
        };
        if phonemize_sentence(&candidate, lex).token_ids.len() > MAX_KOKORO_PHONEME_TOKENS
            && !current.is_empty()
        {
            chunks.push(phonemize_sentence(&current, lex));
            current = piece.trim().to_string();
        } else {
            current = candidate;
        }
    }
    if !current.is_empty() {
        let mut res = phonemize_sentence(&current, lex);
        if res.token_ids.len() > MAX_KOKORO_PHONEME_TOKENS {
            res.token_ids.truncate(MAX_KOKORO_PHONEME_TOKENS);
        }
        chunks.push(res);
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g2p_handles_50_swe_tech_terms() {
        let lex = LexiconStore::new();
        let terms = [
            "kubectl", "k8s", "grpc", "idempotent", "idempotency", "nginx", "postgresql",
            "oauth", "rust", "async", "await", "etcd", "jq", "mutex", "tokio", "wasm",
            "webassembly", "protobuf", "graphql", "kafka", "redis", "kubernetes", "throughput",
            "latency", "webhook", "failover", "sharding", "sql", "nosql", "sqlite", "json",
            "yaml", "toml", "http", "https", "tcp", "udp", "dns", "tls", "ssh", "rest",
            "crud", "orm", "sdk", "cli", "api", "cpu", "gpu", "wasapi", "wgpu",
        ];
        assert_eq!(terms.len(), 50);
        for term in terms {
            let ipa = word_to_ipa(term, &lex);
            assert!(!ipa.is_empty(), "empty IPA for {term}");
            let toks = tokenize_ipa_str(&ipa);
            assert!(!toks.is_empty(), "empty Kokoro tokens for {term} ({ipa})");
        }
    }

    #[test]
    fn normalizes_numbers_versions_and_percentages() {
        let lex = LexiconStore::new();
        let norm = normalize_technical_text("HTTP/2 reached 99.99% on v1.0", &lex);
        assert!(norm.contains("ninety nine point nine nine percent"), "got {norm}");
        assert!(norm.contains("version one point zero"), "got {norm}");
    }
}
