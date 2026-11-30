//! Découpage du texte en mots affichables (point de fixation, pauses, voix).

use crate::dialogue::{Attributor, SpeakerInfo};
use crate::source::{is_scene_break, Document};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    Narration,
    Heading,
    /// Réplique : personnage (index dans `Book::speakers`) si identifié.
    Speech(Option<u16>),
}

#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    /// Index (en caractères) de la lettre de fixation, affichée en rouge.
    pub orp: usize,
    /// Multiplicateur de durée d'affichage.
    pub delay: f32,
    pub para: u32,
    pub voice: Voice,
    pub sentence_start: bool,
}

#[derive(Clone, Debug)]
pub struct Paragraph {
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug)]
pub struct Chapter {
    pub title: String,
    pub start: usize,
}

pub struct Book {
    pub title: String,
    pub words: Vec<Word>,
    pub paragraphs: Vec<Paragraph>,
    pub chapters: Vec<Chapter>,
    pub speakers: Vec<SpeakerInfo>,
    /// Somme cumulée des délais (pour le temps restant).
    pub delay_prefix: Vec<f32>,
}

enum Block {
    Heading(String),
    Break,
    Text(String),
}

impl Book {
    pub fn build(doc: Document) -> Book {
        let blocks: Vec<Block> = doc
            .paragraphs
            .into_iter()
            .map(|p| {
                if is_scene_break(&p) {
                    Block::Break
                } else if is_heading(&p) {
                    Block::Heading(p)
                } else {
                    Block::Text(p)
                }
            })
            .collect();

        let mut attributor = Attributor::new(blocks.iter().filter_map(|b| match b {
            Block::Text(t) => Some(t.as_str()),
            _ => None,
        }));

        let mut b = Builder::default();
        for block in &blocks {
            match block {
                Block::Break => {
                    attributor.reset();
                    if let Some(w) = b.words.last_mut() {
                        w.delay += 1.5;
                    }
                }
                Block::Heading(t) => {
                    attributor.reset();
                    b.chapters.push(Chapter {
                        title: t.replace("--", "—"),
                        start: b.words.len(),
                    });
                    b.begin_paragraph();
                    b.push_text(t, Voice::Heading);
                    b.end_paragraph();
                }
                Block::Text(t) => {
                    let analysis = attributor.process(t);
                    b.begin_paragraph();
                    for seg in &analysis.segments {
                        let voice = if seg.speech {
                            Voice::Speech(analysis.speaker)
                        } else {
                            Voice::Narration
                        };
                        b.push_text(&t[seg.range.clone()], voice);
                    }
                    b.end_paragraph();
                }
            }
        }

        // Début de phrase
        let mut prev_ends = true;
        let mut prev_para = u32::MAX;
        for w in &mut b.words {
            w.sentence_start = prev_ends || w.para != prev_para;
            prev_ends = ends_sentence(&w.text);
            prev_para = w.para;
        }

        let mut delay_prefix = Vec::with_capacity(b.words.len() + 1);
        let mut acc = 0.0f32;
        delay_prefix.push(0.0);
        for w in &b.words {
            acc += w.delay;
            delay_prefix.push(acc);
        }

        Book {
            title: doc.title,
            words: b.words,
            paragraphs: b.paragraphs,
            chapters: b.chapters,
            speakers: attributor.speakers,
            delay_prefix,
        }
    }

    pub fn paragraph_of(&self, word: usize) -> usize {
        self.words.get(word).map(|w| w.para as usize).unwrap_or(0)
    }

    pub fn chapter_of(&self, word: usize) -> Option<usize> {
        if self.chapters.is_empty() || word < self.chapters[0].start {
            return None;
        }
        Some(self.chapters.partition_point(|c| c.start <= word) - 1)
    }

    pub fn sentence_start_before(&self, word: usize) -> usize {
        let mut i = word.min(self.words.len().saturating_sub(1));
        // si on est déjà au début d'une phrase, on remonte à la précédente
        if i > 0 && self.words[i].sentence_start {
            i -= 1;
        }
        while i > 0 && !self.words[i].sentence_start {
            i -= 1;
        }
        i
    }

    pub fn next_sentence_start(&self, word: usize) -> usize {
        let mut i = word + 1;
        while i < self.words.len() && !self.words[i].sentence_start {
            i += 1;
        }
        i.min(self.words.len().saturating_sub(1))
    }
}

#[derive(Default)]
struct Builder {
    words: Vec<Word>,
    paragraphs: Vec<Paragraph>,
    chapters: Vec<Chapter>,
    para_start: usize,
    pending_prefix: String,
}

impl Builder {
    fn begin_paragraph(&mut self) {
        self.para_start = self.words.len();
        self.pending_prefix.clear();
    }

    fn end_paragraph(&mut self) {
        if self.words.len() > self.para_start {
            if let Some(w) = self.words.last_mut() {
                w.delay += 0.8;
            }
            self.paragraphs.push(Paragraph {
                start: self.para_start,
                end: self.words.len(),
            });
        }
    }

    fn push_text(&mut self, text: &str, voice: Voice) {
        let para = self.paragraphs.len() as u32;
        let text = text.replace("--", "—");
        for raw in text.split_whitespace() {
            for piece in split_dashes(raw) {
                let shown: String = piece.chars().filter(|c| !is_quote_char(*c)).collect();
                if shown.is_empty() {
                    continue;
                }
                let punct_only = !shown.chars().any(|c| c.is_alphanumeric());
                let first_in_para = self.words.len() == self.para_start;
                if punct_only {
                    if first_in_para {
                        // tiret de dialogue en début de paragraphe : la couleur suffit
                        if !shown.chars().all(|c| "—–-―".contains(c)) {
                            self.pending_prefix.push_str(&shown);
                        }
                        continue;
                    }
                    if shown.starts_with(['(', '[']) {
                        self.pending_prefix.push_str(&shown);
                        continue;
                    }
                    // ponctuation isolée ("vraiment ?", "là —") : collée au mot précédent
                    let w = self.words.last_mut().unwrap();
                    w.text.push(' ');
                    w.text.push_str(&shown);
                    w.delay = word_delay(&w.text, w.voice);
                    continue;
                }
                let mut shown = shown;
                if !self.pending_prefix.is_empty() {
                    shown = std::mem::take(&mut self.pending_prefix) + &shown;
                }
                self.words.push(Word {
                    orp: orp_index(&shown),
                    delay: word_delay(&shown, voice),
                    text: shown,
                    para,
                    voice,
                    sentence_start: false,
                });
            }
        }
    }
}

fn is_quote_char(c: char) -> bool {
    matches!(c, '"' | '“' | '”' | '«' | '»' | '„' | '‟' | '‹' | '›')
}

/// "marche—même" -> ["marche—", "même"]
fn split_dashes(raw: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let chars: Vec<(usize, char)> = raw.char_indices().collect();
    for (k, &(i, c)) in chars.iter().enumerate() {
        if (c == '—' || c == '―') && k + 1 < chars.len() && chars[k + 1].1.is_alphanumeric() {
            let end = i + c.len_utf8();
            if end > start {
                out.push(&raw[start..end]);
            }
            start = end;
        }
    }
    if start < raw.len() {
        out.push(&raw[start..]);
    }
    out
}

/// Position de la lettre de fixation (Optimal Recognition Point).
pub fn orp_index(word: &str) -> usize {
    let chars: Vec<char> = word.chars().collect();
    let first = chars.iter().position(|c| c.is_alphanumeric());
    let last = chars.iter().rposition(|c| c.is_alphanumeric());
    match (first, last) {
        (Some(f), Some(l)) => {
            let n = l - f + 1;
            let off = match n {
                0..=1 => 0,
                2..=5 => 1,
                6..=9 => 2,
                10..=13 => 3,
                _ => 4,
            };
            f + off
        }
        _ => chars.len() / 2,
    }
}

fn word_delay(word: &str, voice: Voice) -> f32 {
    let core = word.chars().filter(|c| c.is_alphanumeric()).count();
    let mut d = 1.0;
    if core > 7 {
        d += ((core - 7) as f32 * 0.07).min(0.7);
    }
    if word.chars().any(|c| c.is_ascii_digit()) {
        d += 0.3;
    }
    let t = word.trim_end_matches([')', ']', '\'', '’', ' ']);
    if ends_sentence(word) {
        d += 1.2;
    } else if t.ends_with([',', ';', ':', '—', '–']) {
        d += 0.6;
    }
    if voice == Voice::Heading {
        d += 1.0;
    }
    d
}

const ABBREVIATIONS: &[&str] = &[
    "mr.", "mrs.", "ms.", "dr.", "st.", "m.", "mme.", "mlle.", "etc.", "p.", "vs.", "jr.", "sr.",
];

fn ends_sentence(word: &str) -> bool {
    let t = word.trim_end_matches([')', ']', '\'', '’', ' ']);
    if !t.ends_with(['.', '!', '?', '…']) {
        return false;
    }
    let lower = t.to_lowercase();
    !ABBREVIATIONS.contains(&lower.as_str())
}

fn is_heading(p: &str) -> bool {
    let t = p.trim();
    if t.chars().count() > 70 || t.ends_with([',', ';']) {
        return false;
    }
    let lower = t.to_lowercase();
    const STANDALONE: &[&str] = &[
        "prologue", "épilogue", "epilogue", "interlude", "préface", "preface", "introduction",
        "postface", "avant-propos", "foreword", "afterword", "conclusion",
    ];
    if STANDALONE
        .iter()
        .any(|k| lower == *k || (lower.starts_with(k) && lower[k.len()..].starts_with([' ', ':', '.', '—', '-'])))
    {
        return true;
    }
    const NUMBERED: &[&str] = &[
        "chapter", "chapitre", "part", "partie", "livre", "book", "acte", "act", "tome", "volume",
    ];
    for k in NUMBERED {
        if let Some(rest) = lower.strip_prefix(k) {
            if !rest.starts_with([' ', '\u{a0}']) && !rest.is_empty() {
                continue;
            }
            let next = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches(['.', ':', ',', '—', '-']);
            if rest.trim().is_empty()
                || next.chars().all(|c| c.is_ascii_digit()) && !next.is_empty()
                || is_roman(next)
                || NUMBER_WORDS.contains(&next)
            {
                return true;
            }
        }
    }
    false
}

fn is_roman(s: &str) -> bool {
    !s.is_empty() && s.len() <= 7 && s.chars().all(|c| "ivxlcdm".contains(c))
}

const NUMBER_WORDS: &[&str] = &[
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
    "twelve", "first", "second", "third", "last", "un", "une", "deux", "trois", "quatre", "cinq",
    "six", "sept", "huit", "neuf", "dix", "onze", "douze", "premier", "première", "deuxième",
    "second", "seconde", "troisième", "dernier", "dernière",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orp_positions() {
        assert_eq!(orp_index("a"), 0);
        assert_eq!(orp_index("le"), 1);
        assert_eq!(orp_index("lecture"), 2);
        assert_eq!(orp_index("(rapide)"), 3);
        assert_eq!(orp_index("extraordinairement"), 4);
    }

    #[test]
    fn headings() {
        assert!(is_heading("Chapter 1 -- Third"));
        assert!(is_heading("CHAPITRE XII"));
        assert!(is_heading("Prologue"));
        assert!(!is_heading("Part of me wanted to leave."));
        assert!(!is_heading("Chapter and verse, he said, was all he knew"));
    }

    #[test]
    fn tokenization() {
        let doc = Document {
            title: "t".into(),
            paragraphs: vec![
                "\"Hello there,\" said Peter. We'll be-- not friends.".into(),
                "— Tu viens ? dit Marie.".into(),
            ],
        };
        let b = Book::build(doc);
        let texts: Vec<&str> = b.words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(
            texts,
            ["Hello", "there,", "said", "Peter.", "We'll", "be—", "not", "friends.", "Tu", "viens ?", "dit", "Marie."]
        );
        assert!(matches!(b.words[0].voice, Voice::Speech(Some(_))));
        assert_eq!(b.words[2].voice, Voice::Narration);
        assert!(b.words[4].sentence_start);
    }
}
