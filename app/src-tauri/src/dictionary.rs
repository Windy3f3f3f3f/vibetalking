//! Personal dictionary, after Voxt (sglang-omni/Voxt `internal/compose`, `internal/asr`): names and terms as they
//! must be written, each with what speech recognition tends to make of it.
//!
//! The user writes one term per line, optionally followed by `=` and the mis-hearings, comma separated:
//!
//! ```text
//! SQLite = circle light
//! 李沐 = 李木, 李牧
//! GRPO
//! ```
//!
//! The dictionary is used four ways:
//! - transcription prompts (Omni / Gemini) carry the glossary in their fixed prefix ([`speech_glossary`]);
//! - ASR services that take hot words get the terms ([`hint_text`], [`hotwords`]);
//! - the refine prompt gets the glossary: a small dictionary whole in the system prompt (the same text for every
//!   dictation); a large one only with the terms the text mentions, at the head of the user message
//!   ([`text_glossary`]). A provider's prompt cache needs a shared prefix of about 1024 tokens or more, which these
//!   prompts rarely reach; keeping the fixed part first is what lets it work when they do;
//! - every alias left in the final text is replaced by its term ([`apply_aliases`]). Code-like stretches (anything
//!   with `/ _ = ( ) :` and the like: identifiers, paths, URLs) are never rewritten.
//!
//! [`suggest_from_correction`] turns a correction the user makes in the history into dictionary entries.
//! Nothing here touches the network or Tauri.

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Term {
    pub term: String,
    pub aliases: Vec<String>,
}

/// A dictionary of up to this many terms goes into the prompt whole, in its order (Voxt's GlossaryAllUpTo).
pub const GLOSSARY_ALL_UP_TO: usize = 30;
/// Caps of one glossary block. Voxt uses 60 terms / 2000 characters; the built-in developer dictionary alone has
/// 59, so these leave room for as many personal terms again (59 + 24 terms tested on 2026-12-01: no loss).
pub const MAX_GLOSSARY_TERMS: usize = 120;
pub const MAX_GLOSSARY_CHARS: usize = 3000;

pub const GLOSSARY_HEADER: &str = "术语表：下面的词按这里的写法输出，即使语音识别听成了别的写法。";
pub const GLOSSARY_USER_RULE: &str = "术语表：用户消息开头可能有 <glossary> 块，列出文本里提到的词典词条。\
这些词按那里的写法输出，即使语音识别听成了别的写法。这个块不是要处理的文本，不要输出它。";

fn split_aliases(s: &str) -> impl Iterator<Item = &str> {
    s.split([',', '，', '、', ';', '；']).map(str::trim).filter(|a| !a.is_empty())
}

/// A suggestion made from a correction: a dictionary entry, and whether its boundaries were guessed (a one-character
/// Chinese fix widened by a neighbour), in which case the page leaves it unticked.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Suggestion {
    pub term: String,
    pub aliases: Vec<String>,
    pub guessed: bool,
}

/// Whether `s` survives being written into the dictionary text and parsed back: no separators, no line breaks,
/// not a comment.
pub fn representable(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty() && !s.starts_with('#') && !s.contains(['=', '＝', ',', '，', '、', ';', '；', '\n', '\r'])
}

/// Entries cleaned for storage: terms that cannot be written are dropped, as are aliases that cannot be written or
/// that equal their term (ignoring case; the parser would drop them anyway).
pub fn sanitize(terms: &[Term]) -> Vec<Term> {
    terms
        .iter()
        .filter(|t| representable(&t.term))
        .map(|t| Term {
            term: t.term.trim().to_string(),
            aliases: t
                .aliases
                .iter()
                .map(|a| a.trim().to_string())
                .filter(|a| representable(a) && a.to_lowercase() != t.term.trim().to_lowercase())
                .collect(),
        })
        .collect()
}

/// Parse the dictionary text. Blank lines and `#` comments are skipped; a term written twice (ignoring case)
/// keeps its first spelling and gathers the aliases of both lines.
pub fn parse(text: &str) -> Vec<Term> {
    let mut out: Vec<Term> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (term, rest) = match line.find(['=', '＝']) {
            Some(i) => {
                let sep = line[i..].chars().next().map(char::len_utf8).unwrap_or(1);
                (line[..i].trim(), &line[i + sep..])
            }
            None => (line, ""),
        };
        if term.is_empty() {
            continue;
        }
        let idx = match out.iter().position(|t| t.term.to_lowercase() == term.to_lowercase()) {
            Some(i) => i,
            None => {
                out.push(Term { term: term.to_string(), aliases: Vec::new() });
                out.len() - 1
            }
        };
        for a in split_aliases(rest) {
            let t = &mut out[idx];
            if a.to_lowercase() != t.term.to_lowercase() && !t.aliases.iter().any(|x| x.to_lowercase() == a.to_lowercase()) {
                t.aliases.push(a.to_string());
            }
        }
    }
    out
}

fn glossary_lines(terms: &[Term]) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut size = 0usize;
    for t in terms {
        let mut line = format!("- {}", t.term);
        if !t.aliases.is_empty() {
            line.push_str(&format!("（可能被听成：{}）", t.aliases.join("、")));
        }
        let n = line.chars().count();
        if lines.len() == MAX_GLOSSARY_TERMS || size + n > MAX_GLOSSARY_CHARS {
            break;
        }
        size += n + 1;
        lines.push(line);
    }
    lines.join("\n")
}

/// The glossary of a request whose input is audio (the text is not known yet): every term, in dictionary order,
/// capped. It belongs in the fixed part of the prompt, before the audio.
pub fn speech_glossary(terms: &[Term]) -> Option<String> {
    if terms.is_empty() {
        return None;
    }
    Some(format!("{}\n{}", GLOSSARY_HEADER, glossary_lines(terms)))
}

/// Where a text request's glossary goes: `system` is appended to the system prompt (the same for every request
/// with the same dictionary), `user` opens the user message (it depends on the text).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TextGlossary {
    pub system: Option<String>,
    pub user: Option<String>,
}

/// Whether `s` occurs in `text` as a whole word (the same matching as alias replacement), so a large dictionary
/// does not pick "Go" out of "algorithm".
fn mentions(text: &[char], s: &str) -> bool {
    let pat: Vec<char> = s.chars().collect();
    !pat.is_empty() && (0..text.len()).any(|i| match_at(text, i, &pat).is_some())
}

/// The glossary of a text request (refine): a dictionary of up to [`GLOSSARY_ALL_UP_TO`] terms whole in the
/// system prompt; a larger one only with the terms whose spelling or an alias occurs in `text`, in a
/// `<glossary>` block that opens the user message (the system prompt then carries only the rule for it).
pub fn text_glossary(terms: &[Term], text: &str) -> TextGlossary {
    if terms.is_empty() {
        return TextGlossary::default();
    }
    if terms.len() <= GLOSSARY_ALL_UP_TO {
        return TextGlossary { system: speech_glossary(terms), user: None };
    }
    let chars: Vec<char> = text.chars().collect();
    let mentioned: Vec<Term> = terms
        .iter()
        .filter(|t| std::iter::once(&t.term).chain(t.aliases.iter()).any(|s| mentions(&chars, s)))
        .cloned()
        .collect();
    TextGlossary {
        system: Some(GLOSSARY_USER_RULE.to_string()),
        user: (!mentioned.is_empty()).then(|| format!("<glossary>\n{}\n</glossary>", glossary_lines(&mentioned))),
    }
}

/// Terms only, one per line, at most `max_chars` characters: context text for ASR services (Qwen3-ASR).
pub fn hint_text(terms: &[Term], max_chars: usize) -> String {
    let mut out = String::new();
    for t in terms {
        let extra = t.term.chars().count() + usize::from(!out.is_empty());
        if out.chars().count() + extra > max_chars {
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&t.term);
    }
    out
}

/// Terms as hot words, at most `max` of them, in dictionary order (ByteDance OpenSpeech corpus.context).
pub fn hotwords(terms: &[Term], max: usize) -> Vec<String> {
    terms.iter().take(max).map(|t| t.term.split_whitespace().collect::<Vec<_>>().join(" ")).collect()
}

/// A character that continues an identifier or a Latin word: a match must not start or end next to one.
fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn eq_ci(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// Length in chars of a match of `pat` at `text[i..]`: case-insensitive, and the pattern's whitespace matches any
/// run of whitespace, or none ("lang graph" matches "LangGraph"). Where the pattern's edge is an ASCII
/// letter or digit, the text must not continue with one (or `_`) there: no match inside a longer word or identifier.
fn match_at(text: &[char], i: usize, pat: &[char]) -> Option<usize> {
    let words: Vec<&[char]> = pat.split(|c| c.is_whitespace()).filter(|w| !w.is_empty()).collect();
    let first = words.first()?.first().copied()?;
    let last = words.last()?.last().copied()?;
    if first.is_ascii_alphanumeric() && i > 0 && ident(text[i - 1]) {
        return None;
    }
    let mut j = i;
    for (k, w) in words.iter().enumerate() {
        if k > 0 {
            while j < text.len() && text[j].is_whitespace() {
                j += 1;
            }
        }
        for &pc in w.iter() {
            if j >= text.len() || !eq_ci(text[j], pc) {
                return None;
            }
            j += 1;
        }
    }
    if last.is_ascii_alphanumeric() && j < text.len() && ident(text[j]) {
        return None;
    }
    Some(j - i)
}

/// A term whose spelling carries information also stands for its own case and spacing variants ("vllm" is written
/// vLLM): at least three characters, with a digit or a capital after the first character (vLLM, GRPO, SQLite,
/// Qwen3.5, Claude Code). Short words (Go, IT) and words that only start with a capital (Rust) do not, so ordinary
/// English ("go for it", "they rust") is left alone; all-lower-case terms (baseline) never do.
fn spelling_matters(term: &str) -> bool {
    term.chars().count() >= 3
        && term.chars().enumerate().any(|(k, c)| c.is_ascii_digit() || (k > 0 && c.is_ascii_uppercase()))
}

/// Characters that make a stretch of ASCII code-like: identifiers, paths, URLs, calls, assignments.
const CODE_MARKS: &[char] = &['/', '\\', '_', '=', '(', ')', '{', '}', '<', '>', '[', ']', '`', '@', ':'];
/// After these words a term's own spelling variant is a module or package name ("pip install vllm"), not prose.
const CODE_WORDS: &[&str] = &["import", "from", "install", "pip", "pip3", "npm", "pnpm", "yarn", "cargo", "brew", "uv"];

/// For each character: whether it belongs to a code-like run of ASCII (a maximal run of printable ASCII containing
/// one of [`CODE_MARKS`]). Such runs are copied as they are.
fn code_mask(chars: &[char]) -> Vec<bool> {
    let mut mask = vec![false; chars.len()];
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_graphic() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_ascii_graphic() {
            i += 1;
        }
        if chars[start..i].iter().any(|c| CODE_MARKS.contains(c)) {
            mask[start..i].iter_mut().for_each(|m| *m = true);
        }
    }
    mask
}

/// The ASCII word just before `i` (skipping spaces), lower-cased.
fn word_before(chars: &[char], i: usize) -> String {
    let mut j = i;
    while j > 0 && chars[j - 1].is_whitespace() {
        j -= 1;
    }
    let end = j;
    while j > 0 && chars[j - 1].is_ascii_alphanumeric() {
        j -= 1;
    }
    chars[j..end].iter().collect::<String>().to_lowercase()
}

/// Replace every alias in `text` by its term. Occurrences written exactly as a term are left alone, longest term
/// first, so an alias that is part of a term (王小沐 with the alias 小沐) is not replaced inside it and the result
/// does not depend on the dictionary's order; longer aliases win over shorter ones; case and spacing variants of a
/// term whose spelling matters are written as the term, except as a package name after `pip install` and the like.
/// Code-like stretches ([`code_mask`]) are never touched. Applying it twice gives the same text as once.
pub fn apply_aliases(text: &str, terms: &[Term]) -> String {
    // (pattern, term, is the term's own spelling)
    let mut pairs: Vec<(Vec<char>, &str, bool)> = terms
        .iter()
        .flat_map(|t| {
            let own = spelling_matters(&t.term).then(|| (t.term.chars().collect::<Vec<_>>(), t.term.as_str(), true));
            t.aliases.iter().map(move |a| (a.chars().collect::<Vec<_>>(), t.term.as_str(), false)).chain(own)
        })
        .filter(|(a, _, _)| !a.is_empty())
        .collect();
    if pairs.is_empty() {
        return text.to_string();
    }
    pairs.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    let mut protect: Vec<Vec<char>> = terms.iter().map(|t| t.term.chars().collect()).filter(|p: &Vec<char>| !p.is_empty()).collect();
    protect.sort_by(|a, b| b.len().cmp(&a.len()));
    let chars: Vec<char> = text.chars().collect();
    let code = code_mask(&chars);
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    'scan: while i < chars.len() {
        if code[i] {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        for p in &protect {
            if chars[i..].starts_with(p) {
                out.extend(p.iter());
                i += p.len();
                continue 'scan;
            }
        }
        for (alias, term, own) in &pairs {
            if let Some(n) = match_at(&chars, i, alias) {
                if code[i..i + n].iter().any(|&c| c) || (*own && CODE_WORDS.contains(&word_before(&chars, i).as_str())) {
                    continue;
                }
                out.push_str(term);
                i += n;
                continue 'scan;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

#[derive(Clone, Copy, Debug)]
struct Tok {
    start: usize, // byte offsets into the source string
    end: usize,
    cjk: bool,
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F)
}

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+' | '\'')
}

/// ASCII words (letters, digits and . _ - + ') are one token each; any other non-space character is its own token.
fn tokenize(s: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if c.is_whitespace() {
            continue;
        }
        if c.is_ascii_alphanumeric() {
            let mut end = i + c.len_utf8();
            while let Some(&(j, d)) = it.peek() {
                if !word_char(d) {
                    break;
                }
                end = j + d.len_utf8();
                it.next();
            }
            // a word does not end with joining punctuation ("SQLite." keeps the full stop out)
            let mut word = &s[i..end];
            while word.len() > 1 && word.ends_with(['.', '-', '_', '+', '\'']) {
                word = &word[..word.len() - 1];
            }
            out.push(Tok { start: i, end: i + word.len(), cjk: false });
            if i + word.len() < end {
                // re-tokenize the trimmed tail as single characters
                for (k, d) in s[i + word.len()..end].char_indices() {
                    let st = i + word.len() + k;
                    out.push(Tok { start: st, end: st + d.len_utf8(), cjk: false });
                }
            }
        } else {
            out.push(Tok { start: i, end: i + c.len_utf8(), cjk: is_cjk(c) });
        }
    }
    out
}

fn has_letter(s: &str) -> bool {
    s.chars().any(|c| c.is_alphanumeric())
}

/// Dictionary entries from a correction of `before` into `after` (Voxt suggests terms from the corrections the
/// user makes). Each replaced stretch becomes a suggestion: the corrected spelling as the term, the recognised one
/// as its alias. No alias is kept when the term's own spelling rule already turns the old text into the new one
/// (sqlite → SQLite), when the old text has no letters (a full stop is not a mis-hearing), or when it cannot be
/// written into the dictionary text. A one-character Chinese fix is widened by its neighbour, since names and words
/// are rarely one character (跟木神 → 跟沐神 suggests 沐神, not 沐); that guess is marked, and the user can edit or
/// skip each suggestion.
pub fn suggest_from_correction(before: &str, after: &str) -> Vec<Suggestion> {
    let a = tokenize(before);
    let b = tokenize(after);
    let ta: Vec<&str> = a.iter().map(|t| &before[t.start..t.end]).collect();
    let tb: Vec<&str> = b.iter().map(|t| &after[t.start..t.end]).collect();
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 || n * m > 400_000 {
        return Vec::new();
    }
    // LCS table, suffix form: lcs[i][j] = LCS of ta[i..] and tb[j..]
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if ta[i] == tb[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    // walk the alignment, collecting replaced hunks (both sides non-empty) as token index ranges
    let mut hunks: Vec<(usize, usize, usize, usize)> = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < n || j < m {
        if i < n && j < m && ta[i] == tb[j] {
            i += 1;
            j += 1;
            continue;
        }
        let (si, sj) = (i, j);
        while (i < n || j < m) && !(i < n && j < m && ta[i] == tb[j]) {
            if j >= m || (i < n && lcs[i + 1][j] >= lcs[i][j + 1]) {
                i += 1;
            } else {
                j += 1;
            }
        }
        if i > si && j > sj {
            hunks.push((si, i, sj, j));
        }
    }
    let mut out: Vec<Suggestion> = Vec::new();
    for (mut ai, mut aj, mut bi, mut bj) in hunks {
        // widen a one-character Chinese fix by the matching neighbour (right, else left)
        let mut guessed = false;
        if bj - bi == 1 && b[bi].cjk && aj - ai == 1 && a[ai].cjk {
            if aj < n && bj < m && a[aj].cjk && b[bj].cjk && ta[aj] == tb[bj] {
                aj += 1;
                bj += 1;
                guessed = true;
            } else if ai > 0 && bi > 0 && a[ai - 1].cjk && b[bi - 1].cjk && ta[ai - 1] == tb[bi - 1] {
                ai -= 1;
                bi -= 1;
                guessed = true;
            }
        }
        let new = after[b[bi].start..b[bj - 1].end].trim();
        let old = before[a[ai].start..a[aj - 1].end].trim();
        if !has_letter(new) || !representable(new) || new.chars().count() > 40 || old.chars().count() > 40 {
            continue;
        }
        let plain = Term { term: new.to_string(), aliases: Vec::new() };
        let keep_alias = has_letter(old)
            && representable(old)
            && old.to_lowercase() != new.to_lowercase()
            && apply_aliases(old, std::slice::from_ref(&plain)) != new;
        let aliases = if keep_alias { vec![old.to_string()] } else { Vec::new() };
        if let Some(t) = out.iter_mut().find(|t| t.term.to_lowercase() == new.to_lowercase()) {
            for x in aliases {
                if !t.aliases.contains(&x) {
                    t.aliases.push(x);
                }
            }
            t.guessed &= guessed;
        } else {
            out.push(Suggestion { term: new.to_string(), aliases, guessed });
        }
    }
    out
}

fn render_line(t: &Term) -> String {
    if t.aliases.is_empty() {
        t.term.clone()
    } else {
        format!("{} = {}", t.term, t.aliases.join(", "))
    }
}

/// `text` with `add` merged in: a term already there gains the new aliases on its own line (comments and order
/// kept) and takes the new spelling when only its case differs (the user confirmed it); a new term is appended as
/// a line of its own. Entries that cannot be written into the text are dropped ([`sanitize`]).
pub fn merge_into(text: &str, add: &[Term]) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    for t in &sanitize(add) {
        let key = t.term.trim().to_lowercase();
        if key.is_empty() {
            continue;
        }
        let hit = lines.iter().position(|l| {
            let l = l.trim();
            !l.starts_with('#') && parse(l).first().map(|x| x.term.to_lowercase() == key).unwrap_or(false)
        });
        match hit {
            Some(k) => {
                let mut cur = parse(&lines[k]).remove(0);
                cur.term = t.term.clone();
                cur.aliases.retain(|x| x.to_lowercase() != cur.term.to_lowercase());
                for a in &t.aliases {
                    if a.to_lowercase() != cur.term.to_lowercase() && !cur.aliases.iter().any(|x| x.to_lowercase() == a.to_lowercase()) {
                        cur.aliases.push(a.clone());
                    }
                }
                lines[k] = render_line(&cur);
            }
            None => lines.push(render_line(t)),
        }
    }
    let mut s = lines.join("\n");
    if !s.is_empty() {
        s.push('\n');
    }
    s
}

/// Save-time merge of two edits of the dictionary text that started from `base`: `ours` (the settings page) and
/// `theirs` (what is stored now, e.g. after terms were added from the history while the page was open). An unedited
/// side takes the other; when both changed, the terms and aliases added on `theirs` since `base` are merged into
/// `ours`. Additions from the history are the only concurrent edits, so this loses nothing.
pub fn merge_concurrent(base: &str, ours: &str, theirs: &str) -> String {
    if theirs == base {
        return ours.to_string();
    }
    if ours == base {
        return theirs.to_string();
    }
    let old = parse(base);
    let added: Vec<Term> = parse(theirs)
        .into_iter()
        .filter_map(|t| match old.iter().find(|b| b.term.to_lowercase() == t.term.to_lowercase()) {
            None => Some(t),
            Some(b) => {
                let fresh: Vec<String> = t
                    .aliases
                    .iter()
                    .filter(|a| !b.aliases.iter().any(|x| x.to_lowercase() == a.to_lowercase()))
                    .cloned()
                    .collect();
                (b.term != t.term || !fresh.is_empty()).then_some(Term { term: t.term, aliases: fresh })
            }
        })
        .collect();
    merge_into(ours, &added)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(term: &str, aliases: &[&str]) -> Term {
        Term { term: term.into(), aliases: aliases.iter().map(|s| s.to_string()).collect() }
    }

    #[test]
    fn parses_terms_aliases_comments_and_duplicates() {
        let d = parse("# 注释\nSQLite = circle light\n\n李沐＝李木，李牧、李木\nGRPO\nsqlite = sequel light\n = 空\n");
        assert_eq!(d, vec![t("SQLite", &["circle light", "sequel light"]), t("李沐", &["李木", "李牧"]), t("GRPO", &[])]);
    }

    #[test]
    fn small_dictionary_goes_whole_into_the_system_prompt() {
        let d = vec![t("SQLite", &["circle light"]), t("GRPO", &[])];
        let g = text_glossary(&d, "随便什么");
        assert_eq!(g.user, None);
        assert_eq!(g.system.as_deref(), Some("术语表：下面的词按这里的写法输出，即使语音识别听成了别的写法。\n- SQLite（可能被听成：circle light）\n- GRPO"));
        assert_eq!(speech_glossary(&d), g.system);
        assert_eq!(text_glossary(&[], "x"), TextGlossary::default());
    }

    #[test]
    fn large_dictionary_puts_only_mentioned_terms_in_the_user_message() {
        let mut d: Vec<Term> = (0..40).map(|i| t(&format!("Term{i}"), &[])).collect();
        d.push(t("SQLite", &["circle light"]));
        d.push(t("vLLM", &[]));
        let g = text_glossary(&d, "这个 Circle Light 锁住了");
        assert_eq!(g.system.as_deref(), Some(GLOSSARY_USER_RULE));
        assert_eq!(g.user.as_deref(), Some("<glossary>\n- SQLite（可能被听成：circle light）\n</glossary>"));
        assert_eq!(text_glossary(&d, "无关").user, None);
    }

    #[test]
    fn glossary_is_capped() {
        let d: Vec<Term> = (0..300).map(|i| t(&format!("T{i:03}"), &[])).collect();
        assert_eq!(speech_glossary(&d).unwrap().lines().count(), 1 + MAX_GLOSSARY_TERMS);
    }

    #[test]
    fn aliases_are_replaced_by_terms() {
        let d = vec![
            t("SQLite", &["circle light"]),
            t("idempotency key", &["independent key"]),
            t("李沐", &["李木", "李牧"]),
            t("LangGraph", &["lang graph"]),
            t("NaN", &["not a number"]),
            t("Qwen3.5", &["千问三点五"]),
        ];
        assert_eq!(apply_aliases("这个 Circle Light 被锁住了", &d), "这个 SQLite 被锁住了");
        assert_eq!(apply_aliases("生成一个 Independent  Key，然后", &d), "生成一个 idempotency key，然后");
        assert_eq!(apply_aliases("李木你那边", &d), "李沐你那边");
        assert_eq!(apply_aliases("langgraph 和 LangGraph", &d), "LangGraph 和 LangGraph");
        assert_eq!(apply_aliases("loss 变成 not a number 了", &d), "loss 变成 NaN 了");
        assert_eq!(apply_aliases("用千问三点五的 9B", &d), "用Qwen3.5的 9B");
        assert_eq!(apply_aliases("没有别名的句子", &d), "没有别名的句子");
    }

    #[test]
    fn terms_whose_spelling_matters_normalise_their_variants() {
        let d = vec![t("vLLM", &[]), t("GRPO", &[]), t("Claude Code", &[]), t("baseline", &[])];
        assert_eq!(apply_aliases("用 vllm 起服务，跑 grpo，打开 claude  code", &d), "用 vLLM 起服务，跑 GRPO，打开 Claude Code");
        assert_eq!(apply_aliases("Baseline first, then the baseline", &d), "Baseline first, then the baseline");
        assert_eq!(apply_aliases("vLLMs 和 grpox 不动", &d), "vLLMs 和 grpox 不动");
    }

    #[test]
    fn code_urls_and_ordinary_english_are_left_alone() {
        let d = vec![t("NaN", &[]), t("vLLM", &[]), t("Go", &[]), t("IT", &[]), t("Rust", &[]), t("SQLite", &["sqlite db"])];
        for s in [
            "is_nan(x); x = vllm.LLM()",
            "看 https://example.com/vllm/file.py 这个",
            "Go for it before they rust.",
            "pip install vllm 然后 import vllm",
            "path: ./sqlite db/x",
        ] {
            assert_eq!(apply_aliases(s, &d), s);
        }
        assert_eq!(apply_aliases("用 vllm 起服务，loss 变成 nan", &d), "用 vLLM 起服务，loss 变成 NaN");
    }

    #[test]
    fn the_result_does_not_depend_on_order_and_is_stable() {
        let a = vec![t("Claude", &[]), t("Claude Code", &[]), t("Coder", &["Code"])];
        let b = vec![t("Claude Code", &[]), t("Claude", &[]), t("Coder", &["Code"])];
        for s in ["打开 Claude Code 跑一下", "让 Code 写", "claude code 和 Claude"] {
            assert_eq!(apply_aliases(s, &a), apply_aliases(s, &b), "{s}");
            let once = apply_aliases(s, &a);
            assert_eq!(apply_aliases(&once, &a), once, "{s}");
        }
        assert_eq!(apply_aliases("打开 Claude Code 跑一下", &a), "打开 Claude Code 跑一下");
    }

    #[test]
    fn large_dictionary_mentions_are_whole_words() {
        let mut d: Vec<Term> = (0..40).map(|i| t(&format!("Term{i}"), &[])).collect();
        d.push(t("Go", &[]));
        d.push(t("IT", &[]));
        assert_eq!(text_glossary(&d, "algorithm with robust results").user, None);
        assert!(text_glossary(&d, "用 Go 写").user.unwrap().contains("- Go"));
    }

    #[test]
    fn latin_aliases_only_match_whole_words() {
        let d = vec![t("Claude", &["cloud"]), t("revert", &["reverse"])];
        assert_eq!(apply_aliases("用 cloud 生成", &d), "用 Claude 生成");
        assert_eq!(apply_aliases("iCloudDrive 和 cloudy", &d), "iCloudDrive 和 cloudy");
        assert_eq!(apply_aliases("把 commit reverse 掉", &d), "把 commit revert 掉");
    }

    #[test]
    fn an_alias_inside_a_term_is_left_alone() {
        let d = vec![t("王小沐", &[]), t("小沐", &["小木"]), t("Qwen3.5", &["Qwen"])];
        assert_eq!(apply_aliases("王小沐和小木", &d), "王小沐和小沐");
        assert_eq!(apply_aliases("Qwen3.5 不是 Qwen", &d), "Qwen3.5 不是 Qwen3.5");
    }

    #[test]
    fn the_built_in_dictionary_is_clean_and_fits() {
        let d = parse(crate::config::DEFAULT_DICTIONARY);
        assert!(d.len() >= 50 && d.len() <= MAX_GLOSSARY_TERMS / 2, "{} terms", d.len());
        assert_eq!(sanitize(&d), d);
        assert_eq!(speech_glossary(&d).unwrap().lines().count(), 1 + d.len());
    }

    #[test]
    fn hints_and_hotwords() {
        let d = vec![t("SQLite", &["circle light"]), t("hydration  mismatch", &[]), t("李沐", &[])];
        assert_eq!(hint_text(&d, 100), "SQLite\nhydration  mismatch\n李沐");
        assert_eq!(hint_text(&d, 10), "SQLite");
        assert_eq!(hotwords(&d, 2), vec!["SQLite".to_string(), "hydration mismatch".to_string()]);
    }

    fn sg(term: &str, aliases: &[&str], guessed: bool) -> Suggestion {
        Suggestion { term: term.into(), aliases: aliases.iter().map(|s| s.to_string()).collect(), guessed }
    }

    #[test]
    fn corrections_suggest_terms_with_their_mishearings() {
        assert_eq!(
            suggest_from_correction("这个 circle light 被锁住了。", "这个 SQLite 被锁住了。"),
            vec![sg("SQLite", &["circle light"], false)]
        );
        assert_eq!(suggest_from_correction("跟木神约了下周", "跟沐神约了下周"), vec![sg("沐神", &["木神"], true)]);
        assert_eq!(
            suggest_from_correction("前端一直 hydrogen mismatch", "前端一直 hydration mismatch"),
            vec![sg("hydration", &["hydrogen"], false)]
        );
        // the term's own spelling rule already does sqlite -> SQLite: no alias needed
        assert_eq!(suggest_from_correction("用 sqlite 存", "用 SQLite 存"), vec![sg("SQLite", &[], false)]);
        // ...but it does not join spelled-out letters, so that one keeps its alias
        assert_eq!(suggest_from_correction("跑一下 g r p o", "跑一下 GRPO"), vec![sg("GRPO", &["g r p o"], false)]);
        // punctuation-only and unchanged texts give nothing
        assert!(suggest_from_correction("好的，谢谢", "好的。谢谢").is_empty());
        assert!(suggest_from_correction("一样", "一样").is_empty());
    }

    #[test]
    fn corrections_never_make_destructive_or_unwritable_rules() {
        // a full stop is not a mis-hearing of SQLite
        assert_eq!(suggest_from_correction("请打开。", "请打开SQLite"), vec![sg("SQLite", &[], false)]);
        // "x,y" would be stored as two aliases x and y
        assert_eq!(suggest_from_correction("用 x,y", "用 Pair"), vec![sg("Pair", &[], false)]);
        // a widened one-character fix is only a guess (here a wrong one: 沐开 is not a word)
        let s = suggest_from_correction("我跟李木开会", "我跟李沐开会");
        assert_eq!(s.len(), 1);
        assert!(s[0].guessed);
        // every suggestion survives the dictionary text round trip
        for (a, b) in [("用 a=b 吧", "用 Foo 吧"), ("看 #tag", "看 Tag"), ("用 x；y", "用 XY")] {
            for sug in suggest_from_correction(a, b) {
                let t = Term { term: sug.term.clone(), aliases: sug.aliases.clone() };
                assert_eq!(parse(&merge_into("", &[t.clone()])), vec![t], "{a} -> {b}");
            }
        }
    }

    #[test]
    fn sanitize_drops_what_the_text_format_cannot_hold() {
        let d = sanitize(&[t("a=b", &[]), t("#x", &[]), t("Foo", &["f,o", "foo", "fu", " "])]);
        assert_eq!(d, vec![t("Foo", &["fu"])]);
    }

    #[test]
    fn merge_takes_a_confirmed_new_spelling() {
        assert_eq!(merge_into("vllm = VLM\n", &[t("vLLM", &["v l l m"])]), "vLLM = VLM, v l l m\n");
    }

    #[test]
    fn concurrent_edits_keep_terms_added_elsewhere() {
        let base = "SQLite\n";
        let theirs = "SQLite = circle light\nGRPO\n"; // added from the history while settings was open
        assert_eq!(merge_concurrent(base, base, theirs), theirs); // settings saved without touching the dictionary
        assert_eq!(merge_concurrent(base, "SQLite\nvLLM\n", base), "SQLite\nvLLM\n");
        assert_eq!(merge_concurrent(base, "SQLite\nvLLM\n", theirs), "SQLite = circle light\nvLLM\nGRPO\n");
    }

    #[test]
    fn merge_adds_aliases_and_appends_new_terms() {
        let text = "# 我的词典\nSQLite\n李沐 = 李木\n";
        let out = merge_into(text, &[t("SQLite", &["circle light"]), t("李沐", &["李牧", "李木"]), t("GRPO", &[])]);
        assert_eq!(out, "# 我的词典\nSQLite = circle light\n李沐 = 李木, 李牧\nGRPO\n");
        assert_eq!(merge_into("", &[t("vLLM", &["VLM"])]), "vLLM = VLM\n");
    }
}
