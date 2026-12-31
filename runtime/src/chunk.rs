use icu_segmenter::{GraphemeClusterSegmenter, WordSegmenter};

fn sentence(c: char) -> bool {
    matches!(
        c,
        '.' | '!' | '?' | '…' | '。' | '！' | '？' | '\n' | '๚' | '๛'
    )
}

fn phrase(c: char) -> bool {
    matches!(c, ',' | ';' | ':' | '，' | '、' | '—')
}

// Return a byte boundary into the original reply. Never normalize the preview or history.
pub fn boundary(text: &str, limit: usize, done: bool) -> Result<Option<usize>, ()> {
    if text.is_empty() {
        return Ok(None);
    }
    let mut cap = 0;
    let mut soft = None;
    for (i, (byte, c)) in text.char_indices().take(limit).enumerate() {
        cap = byte + c.len_utf8();
        if i + 1 >= 20 && sentence(c) {
            return Ok(Some(cap));
        }
        if i + 1 >= 60 && (phrase(c) || c.is_whitespace()) {
            return Ok(Some(cap));
        }
        if c.is_whitespace() || phrase(c) || sentence(c) {
            soft = Some(cap);
        }
    }
    if cap == text.len() {
        return Ok(done.then_some(cap));
    }
    if let Some(end) = soft {
        return Ok(Some(end));
    }
    // Allow the dictionary to see beyond the limit even for one-scalar provider deltas.
    if !done && text[cap..].chars().take(16).count() < 16 {
        return Ok(None);
    }
    let words = WordSegmenter::new_dictionary(Default::default());
    let graphemes = GraphemeClusterSegmenter::new();
    let mut boundaries = graphemes.segment_str(text).peekable();
    let mut cut = None;
    for end in words.segment_str(text).take_while(|&end| end <= cap) {
        while boundaries.peek().is_some_and(|&b| b < end) {
            boundaries.next();
        }
        if end > 0
            && boundaries.peek() == Some(&end)
            && !text[..end].ends_with(['เ', 'แ', 'โ', 'ใ', 'ไ'])
        {
            cut = Some(end);
        }
    }
    cut.map(Some).ok_or(())
}

pub fn spoken(text: &str) -> String {
    text.replace(|c| sentence(c) || phrase(c), " ")
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragmented_words_marks_and_tail() {
        let text = "สวัสดีครับวันนี้อากาศดีมากประเทศไทย".repeat(5);
        let mut pending = String::new();
        let mut emitted = String::new();
        for c in text.chars() {
            pending.push(c);
            if let Some(end) = boundary(&pending, 12, false).unwrap() {
                let part: String = pending.drain(..end).collect();
                assert!((1..=12).contains(&part.chars().count()));
                emitted.push_str(&part);
                assert!(
                    WordSegmenter::new_dictionary(Default::default())
                        .segment_str(&text)
                        .any(|n| n == emitted.len())
                );
            }
        }
        while let Some(end) = boundary(&pending, 12, true).unwrap() {
            emitted.extend(pending.drain(..end));
        }
        assert_eq!(emitted, text);
        assert!(boundary("ก้", 1, true).is_err());
        assert!(boundary("เก่ง", 1, true).is_err());
        assert!(boundary(&"a".repeat(100), 80, false).is_err());
    }

    #[test]
    fn sentence_phrase_and_safe_tail() {
        let abbreviation = "ตัวอย่างคำภาษาไทยและอื่นๆ ฯลฯ";
        assert_eq!(boundary(abbreviation, 80, false), Ok(None));
        assert_eq!(spoken(abbreviation), abbreviation);
        let sentence = "สวัสดีครับวันนี้อากาศดีมาก!";
        assert_eq!(boundary(sentence, 80, false), Ok(Some(sentence.len())));
        assert_eq!(spoken(sentence), "สวัสดีครับวันนี้อากาศดีมาก");
        let phrase = format!("{},", "สวัสดี".repeat(10));
        assert_eq!(boundary(&phrase, 80, false), Ok(Some(phrase.len())));
        assert_eq!(boundary("ค่ะ", 80, false), Ok(None));
        assert_eq!(boundary("ค่ะ", 80, true), Ok(Some("ค่ะ".len())));
        assert_eq!(boundary("", 80, true), Ok(None));
    }
}
