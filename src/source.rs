//! Chargement d'un fichier (PDF ou texte) et reconstruction des paragraphes.

use std::path::Path;

/// Texte brut d'un livre, découpé en paragraphes.
pub struct Document {
    pub title: String,
    pub paragraphs: Vec<String>,
}

pub fn load(path: &Path) -> Result<Document, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(clean_title)
        .unwrap_or_else(|| "Sans titre".to_owned());

    let bytes = std::fs::read(path).map_err(|e| format!("Impossible de lire le fichier : {e}"))?;

    let paragraphs = match ext.as_str() {
        "pdf" => {
            // pdf-extract peut paniquer sur certains PDF exotiques : on isole l'appel.
            let text = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(&bytes))
                .map_err(|_| "Le PDF n'a pas pu être analysé (format non pris en charge).".to_owned())?
                .map_err(|e| format!("Erreur de lecture du PDF : {e}"))?;
            paragraphs_from_text(&text)
        }
        "txt" | "text" | "md" => paragraphs_from_text(&decode_text(&bytes)),
        other => return Err(format!("Format « .{other} » non pris en charge (PDF ou TXT).")),
    };

    if paragraphs.is_empty() {
        return Err("Aucun texte n'a été trouvé dans ce fichier (PDF scanné ?).".to_owned());
    }
    Ok(Document { title, paragraphs })
}

fn clean_title(stem: &str) -> String {
    let t = stem.replace(['_', '.'], " ");
    let t = t.trim();
    let t = t.strip_suffix(" pdf").unwrap_or(t);
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// UTF-8 (avec ou sans BOM), sinon Windows-1252.
fn decode_text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => bytes.iter().map(|&b| cp1252(b)).collect(),
    }
}

fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž',
        '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}',
        'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9F => HIGH[(b - 0x80) as usize],
        _ => b as char,
    }
}

fn normalize_chars(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'ﬀ' => out.push_str("ff"),
            'ﬁ' => out.push_str("fi"),
            'ﬂ' => out.push_str("fl"),
            'ﬃ' => out.push_str("ffi"),
            'ﬄ' => out.push_str("ffl"),
            'ﬅ' | 'ﬆ' => out.push_str("st"),
            '\t' => out.push(' '),
            '\u{FEFF}' | '\u{200B}' | '\r' => {}
            _ => out.push(c),
        }
    }
    out
}

struct Line {
    indent: usize,
    text: String,
}

/// Reconstruit des paragraphes à partir d'un texte "mis en page" :
/// lignes coupées, sauts de page, numéros de page, césures...
pub fn paragraphs_from_text(raw: &str) -> Vec<String> {
    let raw = normalize_chars(raw);

    // 1. Blocs de lignes séparés par des lignes vides.
    let mut blocks: Vec<Vec<Line>> = Vec::new();
    let mut cur: Vec<Line> = Vec::new();
    for l in raw.lines() {
        let trimmed = l.trim();
        if trimmed.is_empty() || is_page_number(trimmed) {
            if !cur.is_empty() {
                blocks.push(std::mem::take(&mut cur));
            }
            continue;
        }
        let indent = l.chars().take_while(|c| c.is_whitespace()).count();
        cur.push(Line {
            indent,
            text: trimmed.split_whitespace().collect::<Vec<_>>().join(" "),
        });
    }
    if !cur.is_empty() {
        blocks.push(cur);
    }
    if blocks.is_empty() {
        return Vec::new();
    }

    // Longueur "typique" d'une ligne pleine.
    let mut lens: Vec<usize> = blocks
        .iter()
        .flatten()
        .map(|l| l.text.chars().count())
        .collect();
    lens.sort_unstable();
    let typical = lens[(lens.len() * 4 / 5).min(lens.len() - 1)].max(1);

    // Texte où chaque ligne est déjà un paragraphe (export "une ligne = un paragraphe").
    if typical > 160 {
        return blocks
            .into_iter()
            .flatten()
            .map(|l| l.text)
            .collect();
    }

    // 2. Indentation : la 1re ligne des paragraphes est-elle plus indentée que les suivantes ?
    let first_mode = mode(blocks.iter().map(|b| b[0].indent));
    let cont_mode = mode(blocks.iter().flat_map(|b| b.iter().skip(1).map(|l| l.indent)));
    let indent_marks_paragraph = matches!((first_mode, cont_mode), (Some(f), Some(c)) if f > c);
    let cont_indent = cont_mode.unwrap_or(0);

    // 3. Découpage à l'intérieur des blocs.
    let mut paras: Vec<Vec<Line>> = Vec::new();
    for block in blocks {
        let mut cur: Vec<Line> = Vec::new();
        for line in block {
            let starts_new = if let Some(prev) = cur.last() {
                let prev_len = prev.text.chars().count();
                let indented = indent_marks_paragraph && line.indent > cont_indent;
                let short_prev = prev_len * 10 < typical * 7 && ends_sentence(&prev.text);
                indented || (short_prev && starts_like_paragraph(&line.text))
            } else {
                false
            };
            if starts_new {
                paras.push(std::mem::take(&mut cur));
            }
            cur.push(line);
        }
        if !cur.is_empty() {
            paras.push(cur);
        }
    }

    // 4. Recollage des paragraphes coupés par un saut de page.
    let mut merged: Vec<Vec<Line>> = Vec::new();
    for p in paras {
        let should_merge = merged.last().is_some_and(|prev: &Vec<Line>| {
            let last = prev.last().unwrap();
            let first = &p[0];
            let last_full = last.text.chars().count() * 10 >= typical * 8;
            let starts_lower = first.text.chars().next().is_some_and(|c| c.is_lowercase());
            let not_indented = indent_marks_paragraph && first.indent <= cont_indent;
            (starts_lower && !ends_sentence(&last.text))
                || (not_indented && last_full && prev.len() + p.len() > 1)
                || (last_full && !ends_sentence(&last.text) && !is_scene_break(&last.text))
        });
        if should_merge {
            merged.last_mut().unwrap().extend(p);
        } else {
            merged.push(p);
        }
    }

    merged.into_iter().map(|p| join_lines(&p)).collect()
}

fn mode(values: impl Iterator<Item = usize>) -> Option<usize> {
    let mut counts = std::collections::HashMap::new();
    for v in values {
        *counts.entry(v).or_insert(0usize) += 1;
    }
    counts.into_iter().max_by_key(|&(v, c)| (c, usize::MAX - v)).map(|(v, _)| v)
}

fn is_page_number(s: &str) -> bool {
    let core = s.trim_matches(|c: char| c == '-' || c == '–' || c == '—' || c.is_whitespace());
    let core = core
        .strip_prefix("Page ")
        .or_else(|| core.strip_prefix("page "))
        .unwrap_or(core);
    !core.is_empty() && core.len() <= 4 && core.chars().all(|c| c.is_ascii_digit())
}

pub fn is_scene_break(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty()
        && s.chars().count() <= 15
        && s.chars().all(|c| "*#~-–—_=•·⁂◆◇♦ ".contains(c))
}

fn ends_sentence(s: &str) -> bool {
    let t = s.trim_end_matches(['"', '»', '”', '’', '\'', ')', ']', ' ', '\u{a0}']);
    t.ends_with(['.', '!', '?', '…', ':']) || s.ends_with(['"', '»', '”'])
}

fn starts_like_paragraph(s: &str) -> bool {
    s.chars()
        .next()
        .is_some_and(|c| c.is_uppercase() || c.is_ascii_digit() || "\"«“—–-*(".contains(c))
}

fn join_lines(lines: &[Line]) -> String {
    let mut s = String::new();
    for l in lines {
        if s.is_empty() {
            s.push_str(&l.text);
            continue;
        }
        let next_lower = l.text.chars().next().is_some_and(|c| c.is_lowercase());
        let mut it = s.chars().rev();
        let last = it.next();
        let before = it.next();
        if last == Some('\u{AD}') {
            s.pop();
            s.push_str(&l.text);
        } else if last == Some('-') && before.is_some_and(|c| c.is_alphabetic()) && next_lower {
            // césure en fin de ligne : "lec-" + "ture" -> "lecture"
            s.pop();
            s.push_str(&l.text);
        } else {
            s.push(' ');
            s.push_str(&l.text);
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebuilds_indented_paragraphs_across_pages() {
        let raw = "  Premier paragraphe qui est assez long pour remplir\nune ligne entière de texte ici et encore\n   \n  \"Bonjour,\" dit-il.\n   \n  Un autre paragraphe coupé en bas de la page par un saut de\n\nligne qui continue ici.\n";
        let p = paragraphs_from_text(raw);
        assert_eq!(p.len(), 3, "{p:#?}");
        assert!(p[2].contains("saut de ligne qui continue"));
    }

    #[test]
    fn dehyphenates() {
        let raw = "Une phrase avec une cou-\npure de mot.\n";
        assert_eq!(paragraphs_from_text(raw), vec!["Une phrase avec une coupure de mot."]);
    }
}
