//! Détection des dialogues et attribution des répliques aux personnages.
//!
//! Heuristiques (anglais et français) :
//! - répliques entre guillemets `"…"`, `“…”`, `«…»`, ou paragraphe commençant par un tiret `—` ;
//! - incises : `"…," said Peter`, `Peter said`, `said the doctor`, `dit-il`, `répondit Marie`… ;
//! - pronoms (`he said`, `dit-elle`) résolus par le personnage nommé dans le paragraphe ;
//! - « action » d'un personnage dans le paragraphe (`Valentine sourit. "…"`) ;
//! - alternance des interlocuteurs pour les répliques sans incise.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Identifiants réservés pour les voix anonymes qui alternent.
pub const VOICE_A: u16 = 0;
pub const VOICE_B: u16 = 1;
pub const NARRATOR: u16 = 2;

#[derive(Clone, Debug)]
pub struct Segment {
    pub range: Range<usize>,
    pub speech: bool,
}

pub struct Analysis {
    pub segments: Vec<Segment>,
    pub speaker: Option<u16>,
}

#[derive(Clone, Debug)]
pub struct SpeakerInfo {
    pub name: String,
    /// Nombre de répliques attribuées.
    pub lines: usize,
    /// Voix générique (non identifiée) ou narrateur.
    pub generic: bool,
}

pub struct Attributor {
    pub speakers: Vec<SpeakerInfo>,
    ids: HashMap<String, u16>,
    /// mot (minuscule) -> clé canonique d'un personnage connu (vu au moins 2 fois).
    cast_words: HashMap<String, String>,
    /// clé brute -> clé canonique (alias "Miss Pumphrey" -> "pumphrey").
    alias: HashMap<String, String>,
    /// clé canonique -> nom affiché.
    display: HashMap<String, String>,
    last: Option<u16>,
    other: Option<u16>,
}

#[derive(Debug, Clone, PartialEq)]
enum Attr {
    Name(String),
    Descriptive(String),
    Pronoun,
    Plural,
    Narrator,
}

impl Attributor {
    /// Première passe sur tout le livre pour constituer la liste des personnages.
    pub fn new<'a>(paragraphs: impl Iterator<Item = &'a str>) -> Self {
        let mut counts: HashMap<String, usize> = HashMap::new();
        let mut surfaces: HashMap<String, HashMap<String, usize>> = HashMap::new();
        for p in paragraphs {
            let spans = speech_spans(p);
            if spans.is_empty() {
                continue;
            }
            for piece in complement(&spans, p.len()) {
                if let Some((Attr::Name(surface), _)) = find_attribution(&p[piece]) {
                    let key = name_key(&surface);
                    *counts.entry(key.clone()).or_default() += 1;
                    *surfaces.entry(key).or_default().entry(surface).or_default() += 1;
                }
            }
        }

        // Alias : "Colonel Graff" -> "graff" si "graff" existe seul.
        let mut alias: HashMap<String, String> = HashMap::new();
        let mut canon_counts: HashMap<String, usize> = HashMap::new();
        let mut canon_surfaces: HashMap<String, HashMap<String, usize>> = HashMap::new();
        for (key, &n) in &counts {
            let words: Vec<&str> = key.split(' ').collect();
            let mut canon = key.clone();
            if words.len() > 1 {
                let first = words[0].to_owned();
                let last = words[words.len() - 1].to_owned();
                let cf = counts.get(&first).copied().unwrap_or(0);
                let cl = counts.get(&last).copied().unwrap_or(0);
                if cf > 0 || cl > 0 {
                    canon = if cf >= cl { first } else { last };
                }
            }
            alias.insert(key.clone(), canon.clone());
            *canon_counts.entry(canon.clone()).or_default() += n;
            let dst = canon_surfaces.entry(canon).or_default();
            for (s, c) in &surfaces[key] {
                *dst.entry(s.clone()).or_default() += c;
            }
        }

        let mut display = HashMap::new();
        for (canon, s) in canon_surfaces {
            let best = s
                .into_iter()
                .max_by_key(|(name, c)| (*c, usize::MAX - name.len()))
                .map(|(name, _)| name)
                .unwrap_or_else(|| canon.clone());
            display.insert(canon, best);
        }

        let mut cast_words = HashMap::new();
        for (canon, &n) in &canon_counts {
            if n < 2 {
                continue;
            }
            for (key, c) in &alias {
                if c == canon {
                    // le dernier mot d'un nom ("pumphrey") et le nom complet servent à la détection
                    if let Some(last) = key.split(' ').next_back() {
                        cast_words.entry(last.to_owned()).or_insert_with(|| canon.clone());
                    }
                }
            }
            cast_words.insert(canon.clone(), canon.clone());
        }

        let mut a = Attributor {
            speakers: Vec::new(),
            ids: HashMap::new(),
            cast_words,
            alias,
            display,
            last: None,
            other: None,
        };
        a.register("__voice_a", "Voix A", true);
        a.register("__voice_b", "Voix B", true);
        a.register("__narrator", "Narrateur", true);
        a
    }

    fn register(&mut self, key: &str, name: &str, generic: bool) -> u16 {
        if let Some(&id) = self.ids.get(key) {
            return id;
        }
        let id = self.speakers.len() as u16;
        self.speakers.push(SpeakerInfo {
            name: name.to_owned(),
            lines: 0,
            generic,
        });
        self.ids.insert(key.to_owned(), id);
        id
    }

    fn speaker_for_name(&mut self, surface: &str) -> u16 {
        let key = name_key(surface);
        let canon = self.alias.get(&key).cloned().unwrap_or(key);
        let name = self
            .display
            .get(&canon)
            .cloned()
            .unwrap_or_else(|| surface.to_owned());
        self.register(&canon, &name, false)
    }

    fn speaker_for_descriptive(&mut self, phrase: &str) -> u16 {
        let key = phrase.to_lowercase();
        let mut name = String::new();
        let mut chars = phrase.chars();
        if let Some(c) = chars.next() {
            name.extend(c.to_uppercase());
            name.push_str(chars.as_str());
        }
        self.register(&format!("__desc_{key}"), &name, false)
    }

    /// Fin de scène / de chapitre : on oublie la conversation en cours.
    pub fn reset(&mut self) {
        self.last = None;
        self.other = None;
    }

    pub fn process(&mut self, p: &str) -> Analysis {
        let spans = speech_spans(p);
        if spans.is_empty() {
            self.observe_narration(p);
            return Analysis {
                segments: vec![Segment {
                    range: 0..p.len(),
                    speech: false,
                }],
                speaker: None,
            };
        }

        let narration = complement(&spans, p.len());
        let pure_speech = narration
            .iter()
            .all(|r| !p[r.clone()].chars().any(|c| c.is_alphabetic()));

        // Ordre de recherche de l'incise : juste après la 1re réplique, puis avant, puis le reste.
        let first_speech_start = spans[0].start;
        let mut order: Vec<usize> = Vec::new();
        if let Some(i) = narration.iter().position(|r| r.start >= spans[0].end) {
            order.push(i);
        }
        if let Some(i) = narration.iter().position(|r| r.end <= first_speech_start) {
            order.push(i);
        }
        for i in 0..narration.len() {
            if !order.contains(&i) {
                order.push(i);
            }
        }

        let mut speaker = None;
        let mut found = false;
        for &i in &order {
            let r = narration[i].clone();
            if let Some((attr, off)) = find_attribution(&p[r.clone()]) {
                found = true;
                let abs = r.start + off;
                speaker = match attr {
                    Attr::Name(n) => Some(self.speaker_for_name(&n)),
                    Attr::Descriptive(d) => Some(self.speaker_for_descriptive(&d)),
                    Attr::Narrator => Some(NARRATOR),
                    Attr::Plural => None,
                    Attr::Pronoun => self
                        .first_cast_name(p, &narration, Some(abs))
                        .or(self.other.filter(|&o| o != VOICE_A && o != VOICE_B)),
                };
                break;
            }
        }

        if !found {
            speaker = if let Some(name_id) = self.first_cast_name(p, &narration, None) {
                Some(name_id)
            } else if pure_speech {
                // On ne se nomme pas soi-même : "They do love you, Ender." n'est pas dit par Ender.
                let mentioned = self.vocatives(p, &spans);
                match self.alternate() {
                    Some(c) if mentioned.contains(&c) => {
                        self.last.filter(|l| !mentioned.contains(l) && *l > NARRATOR)
                    }
                    c => c,
                }
            } else {
                None
            };
        }

        self.turn(speaker);
        if let Some(id) = speaker {
            self.speakers[id as usize].lines += 1;
        }
        // "I'm sorry, Ender," : la personne interpellée répondra probablement.
        if let Some(&addressee) = self.vocatives(p, &spans).first()
            && Some(addressee) != speaker {
                self.other = Some(addressee);
            }

        let mut segments: Vec<Segment> = spans
            .into_iter()
            .map(|range| Segment { range, speech: true })
            .chain(narration.into_iter().map(|range| Segment {
                range,
                speech: false,
            }))
            .collect();
        segments.sort_by_key(|s| s.range.start);
        Analysis { segments, speaker }
    }

    /// Prochain interlocuteur quand une réplique n'a aucune incise.
    fn alternate(&self) -> Option<u16> {
        if let Some(o) = self.other {
            return Some(o);
        }
        match self.last {
            None => Some(VOICE_A),
            Some(VOICE_A) => Some(VOICE_B),
            Some(VOICE_B) => Some(VOICE_A),
            Some(_) => None,
        }
    }

    fn turn(&mut self, who: Option<u16>) {
        match who {
            Some(x) => {
                if self.last != Some(x) {
                    if self.last.is_some() {
                        self.other = self.last;
                    } else if self.other == Some(x) {
                        self.other = None;
                    }
                    self.last = Some(x);
                }
            }
            None => {
                if self.last.is_some() {
                    self.other = self.last;
                }
                self.last = None;
            }
        }
    }

    fn observe_narration(&mut self, p: &str) {
        let words = p.split_whitespace().count();
        if words > 60 {
            self.reset();
            return;
        }
        if let Some(id) = self.first_cast_name(p, &[0..p.len()], None) {
            // "Ender nodded." : un tour de parole non verbal.
            if self.last != Some(id) {
                self.other = self.last.or(self.other);
                self.last = Some(id);
            }
        } else {
            let first = p
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase();
            if matches!(first.as_str(), "he" | "she" | "il" | "elle") {
                std::mem::swap(&mut self.last, &mut self.other);
            }
        }
    }

    fn cast_id(&mut self, word: &str) -> Option<u16> {
        if !is_capitalized(word) || word.ends_with("'s") || word.ends_with("’s") {
            return None;
        }
        let canon = self.cast_words.get(&word.to_lowercase())?.clone();
        let name = self.display.get(&canon).cloned().unwrap_or(canon.clone());
        Some(self.register(&canon, &name, false))
    }

    /// Premier personnage connu *sujet* d'une proposition de la narration
    /// ("Peter smiled", "Then Valentine said", "The doctor was trembling"),
    /// éventuellement avant la position `before`.
    fn first_cast_name(
        &mut self,
        p: &str,
        narration: &[Range<usize>],
        before: Option<usize>,
    ) -> Option<u16> {
        for r in narration {
            for clause in clauses(&p[r.clone()]) {
                let mut i = 0;
                while i < clause.len() {
                    let l = clause[i].w.to_lowercase();
                    let titled = is_title(&l) && clause.get(i + 1).is_some_and(|t| is_capitalized(t.w));
                    if LEADERS.contains(&l.as_str()) || titled {
                        i += 1;
                    } else {
                        break;
                    }
                }
                let Some(t) = clause.get(i) else { continue };
                if before.is_some_and(|b| r.start + t.off >= b) {
                    return None;
                }
                if let Some(id) = self.cast_id(t.w) {
                    return Some(id);
                }
                // personnage désigné ("the doctor") déjà rencontré comme locuteur
                let l = t.w.to_lowercase();
                if matches!(l.as_str(), "the" | "le" | "la") {
                    for n in [2, 3] {
                        if clause.len() >= i + n {
                            let phrase: Vec<String> =
                                clause[i..i + n].iter().map(|t| t.w.to_lowercase()).collect();
                            let key = format!("__desc_{}", phrase.join(" "));
                            if let Some(&id) = self.ids.get(&key) {
                                return Some(id);
                            }
                        }
                    }
                }
            }
        }
        None
    }

    /// Personnages interpellés dans une réplique : "I'm sorry, Ender," / "Peter, stop it".
    fn vocatives(&mut self, p: &str, spans: &[Range<usize>]) -> Vec<u16> {
        let mut out = Vec::new();
        for r in spans {
            let toks: Vec<&str> = p[r.clone()].split_whitespace().collect();
            for (k, raw) in toks.iter().enumerate() {
                let core = raw.trim_matches(|c: char| !c.is_alphanumeric());
                let after_ok = raw
                    .trim_end_matches(['"', '”', '»', '\''])
                    .ends_with([',', '.', '?', '!']);
                let before_ok = k == 0 || toks[k - 1].ends_with(',');
                if after_ok && before_ok
                    && let Some(id) = self.cast_id(core) {
                        out.push(id);
                    }
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Repérage des répliques

const OPEN_QUOTES: &[char] = &['“', '«', '„'];
const CLOSE_QUOTES: &[char] = &['”', '»'];

/// Plages (en octets) du paragraphe qui sont des paroles.
pub fn speech_spans(p: &str) -> Vec<Range<usize>> {
    let lead = p.len() - p.trim_start().len();
    let rest = &p[lead..];
    let dash_dialogue = rest.starts_with(['—', '–', '―'])
        || rest.starts_with("--")
        || rest.starts_with("- ");

    let mut spans = Vec::new();
    if dash_dialogue {
        // Dialogue "à la française" : tout le paragraphe, jusqu'au » final éventuel.
        let end = p.find('»').map(|i| i + '»'.len_utf8()).unwrap_or(p.len());
        spans.push(lead..end);
        spans = remove_incises(p, spans);
        if end < p.len() {
            spans.extend(quote_spans(p, end).into_iter().map(|(r, _)| r));
        }
    } else {
        let mut guillemets = Vec::new();
        for (r, french) in quote_spans(p, 0) {
            if french {
                guillemets.push(r);
            } else {
                spans.push(r);
            }
        }
        spans.extend(remove_incises(p, guillemets));
        spans.sort_by_key(|r| r.start);
    }
    spans.retain(|r| p[r.clone()].chars().any(|c| c.is_alphanumeric()));
    spans
}

/// Paires de guillemets à partir de `from`. Le booléen indique des guillemets français.
fn quote_spans(p: &str, from: usize) -> Vec<(Range<usize>, bool)> {
    let mut spans = Vec::new();
    let mut open: Option<(usize, bool)> = None;
    for (i, c) in p[from..].char_indices() {
        let i = i + from;
        if c == '"' {
            match open {
                Some((s, f)) => {
                    spans.push((s..i + 1, f));
                    open = None;
                }
                None => open = Some((i, false)),
            }
        } else if OPEN_QUOTES.contains(&c) {
            if open.is_none() {
                open = Some((i, c == '«'));
            }
        } else if CLOSE_QUOTES.contains(&c)
            && let Some((s, f)) = open {
                spans.push((s..i + c.len_utf8(), f));
                open = None;
            }
    }
    if let Some((s, f)) = open {
        // Réplique qui continue au paragraphe suivant.
        spans.push((s..p.len(), f));
    }
    spans
}

/// Retire des répliques les incises du type « …, dit-il, … » ou « … ? demanda Marie. »
fn remove_incises(p: &str, spans: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for span in spans {
        let mut cursor = span.start;
        let text = &p[span.clone()];
        let mut search_from = 0;
        while let Some(rel) = text[search_from..].find([',', '?', '!', '…']) {
            let punct = span.start + search_from + rel;
            let after_punct = punct + p[punct..].chars().next().unwrap().len_utf8();
            if after_punct >= span.end {
                break;
            }
            let incise_end = p[after_punct..span.end]
                .find([',', '.', '!', '?', '…', '—', '–', '»'])
                .map(|i| {
                    let j = after_punct + i;
                    j + p[j..].chars().next().unwrap().len_utf8()
                })
                .unwrap_or(span.end)
                .min(span.end);
            let candidate = &p[after_punct..incise_end];
            if starts_with_speech_verb(candidate) && find_attribution(candidate).is_some() {
                if after_punct > cursor {
                    out.push(cursor..after_punct);
                }
                cursor = incise_end;
            }
            search_from = (incise_end.max(after_punct)) - span.start;
            if search_from >= text.len() {
                break;
            }
        }
        if cursor < span.end {
            out.push(cursor..span.end);
        }
    }
    out
}

fn starts_with_speech_verb(s: &str) -> bool {
    clauses(s)
        .first()
        .and_then(|c| c.first())
        .is_some_and(|t| {
            let lw = t.w.to_lowercase();
            is_verb(&lw) || split_inversion(&lw).is_some_and(|(v, _)| is_verb(v))
        })
}

/// Complément d'un ensemble trié de plages dans 0..len.
fn complement(spans: &[Range<usize>], len: usize) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut cur = 0;
    for r in spans {
        if r.start > cur {
            out.push(cur..r.start);
        }
        cur = cur.max(r.end);
    }
    if cur < len {
        out.push(cur..len);
    }
    out
}

// ---------------------------------------------------------------------------
// Analyse de la narration autour des répliques

struct Tok<'a> {
    w: &'a str,
    off: usize,
}

/// Découpe en propositions (séparées par la ponctuation), mots nettoyés.
fn clauses(s: &str) -> Vec<Vec<Tok<'_>>> {
    let mut out = Vec::new();
    let mut cur: Vec<Tok> = Vec::new();
    let mut idx = 0;
    for raw in s.split_inclusive(char::is_whitespace) {
        let off = idx;
        idx += raw.len();
        let raw_trim = raw.trim_end();
        // découpe sur les tirets cadratins collés : "be--not", "là—et"
        let mut parts: Vec<(usize, &str)> = Vec::new();
        let mut start = 0;
        for (i, c) in raw_trim.char_indices() {
            if c == '—' || c == '–' || (c == '-' && raw_trim[i..].starts_with("--")) {
                if i > start {
                    parts.push((start, &raw_trim[start..i]));
                }
                parts.push((i, "—"));
                start = i + c.len_utf8();
            } else if c == '-' && i > 0 && raw_trim[..i].ends_with('-') {
                start = i + 1;
            }
        }
        if start < raw_trim.len() {
            parts.push((start, &raw_trim[start..]));
        }

        for (o, part) in parts {
            let w = part.trim_matches(|c: char| !c.is_alphanumeric());
            let ends_clause = part == "—"
                || part.ends_with([',', ';', ':', '!', '?', '…', ')', '"', '»', '”', '“', '«'])
                || part.starts_with(['"', '«', '“', '('])
                || (part.ends_with('.') && !is_title(&w.to_lowercase()));
            if part.starts_with(['"', '«', '“', '(']) && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            if !w.is_empty() {
                let w_off = off + o + part.find(w).unwrap_or(0);
                cur.push(Tok { w, off: w_off });
            }
            if ends_clause && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Cherche une incise d'attribution dans un morceau de narration.
/// Renvoie l'attribution et la position (octets) du verbe dans `s`.
fn find_attribution(s: &str) -> Option<(Attr, usize)> {
    for clause in clauses(s) {
        for (i, t) in clause.iter().enumerate() {
            let lw = t.w.to_lowercase();
            if let Some((verb, pron)) = split_inversion(&lw)
                && is_verb(verb) {
                    let a = match pron {
                        "il" | "elle" => Attr::Pronoun,
                        "je" => Attr::Narrator,
                        _ => Attr::Plural,
                    };
                    return Some((a, t.off));
                }
            if !is_verb(&lw) {
                continue;
            }
            // "told Ender" : complément, jamais sujet inversé
            if !OBJECT_VERBS.contains(&lw.as_str())
                && let Some(a) = subject_after(&clause[i + 1..]) {
                    return Some((a, t.off));
                }
            if let Some(a) = subject_before(&clause[..i]) {
                return Some((a, t.off));
            }
        }
    }
    None
}

fn subject_after(ws: &[Tok]) -> Option<Attr> {
    let first = ws.first()?;
    let lw = first.w.to_lowercase();
    if let Some(a) = pronoun(&lw) {
        return Some(a);
    }
    if let Some(noun) = lw.strip_prefix("l'").or_else(|| lw.strip_prefix("l’"))
        && noun.chars().all(|c| c.is_alphabetic()) && !noun.is_empty() {
            return Some(Attr::Descriptive(first.w.to_owned()));
        }
    if ARTICLES.contains(&lw.as_str()) {
        let mut phrase = vec![first.w];
        for t in ws.iter().skip(1).take(2) {
            let l = t.w.to_lowercase();
            if is_capitalized(t.w) || STOP.contains(&l.as_str()) || l.ends_with("ly") {
                break;
            }
            phrase.push(t.w);
        }
        if phrase.len() > 1 {
            return Some(Attr::Descriptive(phrase.join(" ").to_lowercase()));
        }
        return None;
    }
    if is_name_word(first.w) || (is_title(&lw) && ws.get(1).is_some_and(|t| is_name_word(t.w))) {
        let mut name = Vec::new();
        for t in ws.iter().take(3) {
            let l = t.w.to_lowercase();
            if is_name_word(t.w) || (name.is_empty() && is_title(&l)) {
                name.push(t.w);
            } else {
                break;
            }
        }
        return Some(Attr::Name(name.join(" ")));
    }
    None
}

fn subject_before(ws: &[Tok]) -> Option<Attr> {
    let mut end = ws.len();
    // adverbe intercalé : "Peter quietly said", "Marie doucement dit"
    if end > 0 {
        let l = ws[end - 1].w.to_lowercase();
        if (l.ends_with("ly") || l.ends_with("ment")) && l.len() > 4 {
            end -= 1;
        }
    }
    if end == 0 {
        return None;
    }
    let last = &ws[end - 1];
    let lw = last.w.to_lowercase();
    if let Some(a) = pronoun(&lw) {
        return Some(a);
    }
    if is_name_word(last.w) {
        let mut start = end - 1;
        while start > 0
            && end - start < 3
            && (is_name_word(ws[start - 1].w) || is_title(&ws[start - 1].w.to_lowercase()))
        {
            start -= 1;
        }
        let name: Vec<&str> = ws[start..end].iter().map(|t| t.w).collect();
        return Some(Attr::Name(name.join(" ")));
    }
    // "the nurse asked", "le docteur demanda"
    for k in (end.saturating_sub(3)..end.saturating_sub(1)).rev() {
        let l = ws[k].w.to_lowercase();
        if ARTICLES.contains(&l.as_str()) {
            let words = &ws[k..end];
            if words[1..].iter().all(|t| {
                let l = t.w.to_lowercase();
                !is_capitalized(t.w) && !STOP.contains(&l.as_str())
            }) {
                let phrase: Vec<&str> = words.iter().map(|t| t.w).collect();
                return Some(Attr::Descriptive(phrase.join(" ").to_lowercase()));
            }
            break;
        }
    }
    None
}

fn pronoun(lw: &str) -> Option<Attr> {
    match lw {
        "he" | "she" | "il" | "elle" => Some(Attr::Pronoun),
        "i" | "je" | "j" => Some(Attr::Narrator),
        "they" | "we" | "ils" | "elles" | "on" | "nous" | "someone" | "somebody" | "quelqu'un" => {
            Some(Attr::Plural)
        }
        _ => None,
    }
}

fn split_inversion(lw: &str) -> Option<(&str, &str)> {
    const SUFFIXES: &[(&str, &str)] = &[
        ("-t-il", "il"),
        ("-t-elle", "elle"),
        ("-t-on", "on"),
        ("-t-ils", "ils"),
        ("-t-elles", "elles"),
        ("-il", "il"),
        ("-elle", "elle"),
        ("-ils", "ils"),
        ("-elles", "elles"),
        ("-on", "on"),
        ("-je", "je"),
        ("-nous", "nous"),
        ("-vous", "vous"),
    ];
    SUFFIXES
        .iter()
        .find_map(|(suf, pron)| lw.strip_suffix(suf).map(|v| (v, *pron)))
}

fn is_capitalized(w: &str) -> bool {
    w.chars().next().is_some_and(|c| c.is_uppercase())
}

fn is_name_word(w: &str) -> bool {
    is_capitalized(w)
        && w.chars().any(|c| c.is_lowercase())
        && !NOT_NAMES.contains(&w.to_lowercase().as_str())
        && !w.ends_with("'s")
        && !w.ends_with("’s")
}

fn is_title(lw: &str) -> bool {
    TITLES.contains(&lw)
}

/// Clé normalisée d'un nom : minuscules, sans titre de civilité.
fn name_key(surface: &str) -> String {
    let words: Vec<String> = surface.split(' ').map(|w| w.to_lowercase()).collect();
    let mut start = 0;
    while start + 1 < words.len() && is_title(&words[start]) {
        start += 1;
    }
    words[start..].join(" ")
}

fn is_verb(lw: &str) -> bool {
    thread_local! {
        static VERBS: HashSet<&'static str> = SPEECH_VERBS.iter().copied().collect();
    }
    VERBS.with(|v| v.contains(lw))
}

const SPEECH_VERBS: &[&str] = &[
    // anglais
    "said", "says", "asked", "asks", "replied", "replies", "answered", "answers", "whispered",
    "whispers", "shouted", "shouts", "cried", "cries", "yelled", "yells", "called", "murmured",
    "muttered", "mutters", "added", "continued", "insisted", "explained", "told", "demanded",
    "snapped", "sneered", "screamed", "retorted", "exclaimed", "protested", "suggested",
    "admitted", "agreed", "repeated", "interrupted", "offered", "observed", "warned", "announced",
    "declared", "laughed", "growled", "hissed", "mumbled", "stammered", "groaned", "sighed",
    "pleaded", "begged", "corrected", "conceded", "remarked", "responded", "shrieked", "roared",
    "bellowed", "grunted", "persisted", "urged", "joked", "teased", "promised", "complained",
    "objected", "argued", "concluded", "ordered", "commanded", "prompted", "mused", "breathed",
    "chimed", "began", "went", "snarled", "barked", "wailed", "sobbed", "gasped", "chuckled",
    "giggled", "reminded", "assured", "lied", "spoke",
    // français
    "dit", "dis", "demanda", "demande", "répondit", "répond", "s'écria", "écria", "s’écria",
    "murmura", "murmure", "chuchota", "chuchote", "cria", "crie", "ajouta", "ajoute", "reprit",
    "reprend", "répliqua", "réplique", "lança", "lance", "souffla", "souffle", "déclara",
    "déclare", "poursuivit", "poursuit", "continua", "continue", "fit", "interrogea", "hurla",
    "hurle", "grogna", "grommela", "rétorqua", "expliqua", "explique", "insista", "insiste",
    "protesta", "proposa", "admit", "avoua", "observa", "remarqua", "objecta", "conclut",
    "annonça", "gronda", "bredouilla", "balbutia", "marmonna", "marmonne", "siffla",
    "s'exclama", "s’exclama", "exclama", "soupira", "soupire", "intervint", "coupa", "enchaîna",
    "renchérit", "railla", "plaisanta", "confirma", "acquiesça", "assura", "supplia", "ordonna",
    "gémit", "sanglota", "rugit", "glapit", "articula", "précisa", "corrigea", "conseilla",
    "questionna", "s'enquit", "s’enquit", "commença", "lâcha", "trancha", "railla", "ricana",
    "s'étonna", "s’étonna", "s'impatienta", "s’impatienta", "rappela", "risqua", "hasarda",
    "approuva", "nota", "jeta", "rétorque", "demandai", "répondis", "dis-je",
];

/// Verbes dont le nom qui suit est un complément ("told Ender"), pas le sujet.
const OBJECT_VERBS: &[&str] = &[
    "told", "warned", "reminded", "assured", "promised", "ordered", "commanded", "urged",
    "begged", "teased", "offered", "corrected", "interrupted", "called",
];

/// Mots qui peuvent précéder le sujet d'une proposition.
const LEADERS: &[&str] = &[
    "then", "but", "and", "so", "now", "suddenly", "finally", "still", "when", "as", "while",
    "at", "last", "et", "mais", "puis", "alors", "soudain", "enfin", "aussitôt", "lorsque",
];

const ARTICLES: &[&str] = &[
    "the", "a", "an", "his", "her", "their", "le", "la", "les", "un", "une", "son", "sa", "ses",
    "leur", "mon", "ma", "notre",
];

const STOP: &[&str] = &[
    "to", "at", "from", "behind", "with", "and", "as", "in", "on", "who", "of", "before", "after",
    "into", "for", "but", "then", "again", "too", "while", "when", "that", "softly", "quietly",
    "about", "over", "up", "down", "out", "off", "back", "through", "across", "around", "like",
    "than", "so", "just", "not", "never", "was", "is", "had", "has", "were", "be", "it",
    "à", "au", "aux", "de", "du", "des", "avec", "et", "en", "qui", "que", "dans", "sur", "pour",
    "derrière", "devant", "puis", "encore", "aussi", "doucement",
];

const TITLES: &[&str] = &[
    "mr", "mrs", "ms", "miss", "dr", "doctor", "colonel", "major", "general", "captain",
    "lieutenant", "sergeant", "admiral", "commander", "professor", "sir", "lady", "lord",
    "madam", "madame", "monsieur", "mademoiselle", "m", "mme", "mlle", "maître", "docteur",
    "capitaine", "général", "commandant", "sister", "father", "mother", "uncle", "aunt", "saint",
    "st", "king", "queen", "prince", "princess", "roi", "reine", "père", "mère", "oncle", "tante",
    "frère", "sœur",
];

const NOT_NAMES: &[&str] = &[
    "i", "he", "she", "it", "they", "we", "you", "his", "her", "their", "its", "our", "my", "your",
    "the", "a", "an", "and", "but", "so", "then", "now", "when", "if", "as", "yes", "no", "oh",
    "well", "this", "that", "these", "those", "there", "here", "what", "who", "whom", "why", "how",
    "where", "after", "before", "while", "though", "although", "because", "still", "just", "even",
    "only", "again", "maybe", "perhaps", "okay", "ok", "all", "both", "some", "someone",
    "somebody", "everyone", "everybody", "nobody", "anyone", "one", "nothing", "something", "sir",
    "not", "at", "in", "on", "of", "for", "with", "by", "from", "to", "or", "nor", "yet", "until",
    "unless", "once", "since", "instead", "suddenly", "finally", "later", "soon", "today",
    "tomorrow", "yesterday", "good", "thanks", "thank", "please", "sorry", "hey", "hi", "hello",
    "il", "elle", "ils", "elles", "on", "je", "tu", "nous", "vous", "le", "la", "les", "un", "une",
    "des", "et", "mais", "puis", "alors", "quand", "si", "oui", "non", "ce", "cet", "cette", "ces",
    "ça", "cela", "qui", "que", "quoi", "pourquoi", "comment", "où", "mon", "ma", "mes", "ton",
    "ta", "tes", "son", "sa", "ses", "leur", "leurs", "aussi", "enfin", "donc", "ensuite",
    "pourtant", "soudain", "lorsque", "comme", "tout", "tous", "toute", "toutes", "personne",
    "rien", "chacun", "bien", "merci", "pardon", "bon", "eh", "ah", "hé", "voilà", "voici",
    "après", "avant", "pendant", "depuis", "dans", "sur", "sous", "avec", "sans", "pour", "par",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn speaker_name(a: &Attributor, id: Option<u16>) -> String {
        id.map(|i| a.speakers[i as usize].name.clone())
            .unwrap_or_else(|| "?".into())
    }

    #[test]
    fn english_attribution() {
        let paras = [
            "\"Are you all right, Andrew?\" asked Miss Pumphrey.",
            "\"I'm fine,\" Ender said.",
            "\"Good,\" said Miss Pumphrey.",
            "\"Really fine,\" Ender said.",
            "\"Hi,\" said Valentine.",
            "\"Bye,\" Valentine said.",
            "Valentine saw it too. \"Now he's like us,\" she said.",
            "\"Catch him!\" cried the nurse.",
        ];
        let mut a = Attributor::new(paras.iter().copied());
        let got: Vec<String> = paras
            .iter()
            .map(|p| {
                let s = a.process(p).speaker;
                speaker_name(&a, s)
            })
            .collect();
        assert_eq!(
            got,
            [
                "Miss Pumphrey",
                "Ender",
                "Miss Pumphrey",
                "Ender",
                "Valentine",
                "Valentine",
                "Valentine",
                "The nurse"
            ]
        );
    }

    #[test]
    fn french_dash_dialogue() {
        let paras = [
            "— Bonjour, dit Marie. Tu viens ?",
            "— Oui, répondit Paul.",
            "— Alors dépêche-toi, dit Marie.",
            "— J'arrive, dit Paul.",
            "— Vraiment ?",
            "— Promis.",
        ];
        let mut a = Attributor::new(paras.iter().copied());
        let res: Vec<Analysis> = paras.iter().map(|p| a.process(p)).collect();
        let names: Vec<String> = res.iter().map(|r| speaker_name(&a, r.speaker)).collect();
        assert_eq!(names, ["Marie", "Paul", "Marie", "Paul", "Marie", "Paul"]);
        // l'incise "dit Marie." n'est pas une réplique
        let p = paras[0];
        let narr: Vec<&str> = res[0]
            .segments
            .iter()
            .filter(|s| !s.speech)
            .map(|s| p[s.range.clone()].trim())
            .collect();
        assert_eq!(narr, ["dit Marie."]);
    }

    #[test]
    fn anonymous_alternation() {
        let paras = ["\"One.\"", "\"Two.\"", "\"Three.\""];
        let mut a = Attributor::new(paras.iter().copied());
        let ids: Vec<Option<u16>> = paras.iter().map(|p| a.process(p).speaker).collect();
        assert_eq!(ids, [Some(VOICE_A), Some(VOICE_B), Some(VOICE_A)]);
    }
}
