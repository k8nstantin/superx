//! The words of a stage: where its input and output go, what is quoted, and
//! the paths its words name.

/// The characters around a word that group stages.
const GROUPS: [char; 4] = ['(', ')', '{', '}'];

/// The words of a stage without what groups them.
pub fn bare(stage: &str) -> impl Iterator<Item = &str> {
    let words = stage.split_whitespace();
    words
        .map(|word| word.trim_matches(GROUPS))
        .filter(|word| !word.is_empty())
}

/// Whether a word says where input or output go.
fn is_redirection(word: &str) -> bool {
    word.contains(">&")
        || word.contains("&>")
        || ["<", ">", "1>", "2>"]
            .iter()
            .any(|sign| word.starts_with(sign))
        || word == "&"
}

/// Whether the file such a word points at is the next word: `> out.txt`.
fn points_at_the_next(word: &str) -> bool {
    [">", ">>", "<", "1>", "1>>", "2>", "2>>", "&>", "&>>"].contains(&word)
}

/// The words of a stage but for where its input and output go.
#[must_use]
pub fn without_redirections(stage: &str) -> String {
    let mut is_target = false;
    let words = stage.split_whitespace().filter(|word| {
        if std::mem::take(&mut is_target) {
            return false;
        }
        is_target = points_at_the_next(word);
        !is_redirection(word)
    });
    words.collect::<Vec<_>>().join(" ")
}

/// A word as the shell reads it: quotes group and are taken off.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Word {
    /// Its text.
    pub text: String,
    /// Whether a part of it was quoted: a quoted `>` is text.
    pub is_quoted: bool,
}

/// The words of a stage as the shell reads them.
#[must_use]
pub fn read(stage: &str) -> Vec<Word> {
    let mut words = Vec::new();
    let mut word: Option<Word> = None;
    let mut quote: Option<char> = None;
    let mut chars = stage.chars();
    while let Some(c) = chars.next() {
        if quote.is_none() && c.is_whitespace() {
            words.extend(word.take());
            continue;
        }
        let is_quote = match quote {
            None => c == '\'' || c == '"',
            Some(open) => c == open,
        };
        let own = word.get_or_insert_default();
        if is_quote {
            quote = quote.is_none().then_some(c);
            own.is_quoted = true;
        } else if c == '\\' && quote != Some('\'') {
            own.text.extend(chars.next());
        } else {
            own.text.push(c);
        }
    }
    words.extend(word);
    words
}

/// Of a stage's words as the shell reads them, those after its program, but
/// for where its input and output go.
#[must_use]
pub fn arguments(stage: &str) -> Vec<String> {
    let mut is_target = false;
    let kept = read(stage).into_iter().filter(|word| {
        if std::mem::take(&mut is_target) {
            return false;
        }
        let points = !word.is_quoted && is_redirection(&word.text);
        is_target = points && points_at_the_next(&word.text);
        !points
    });
    let before = |word: &String| {
        let word = word.trim_matches(GROUPS);
        word.is_empty() || super::stages::is_before_a_program(word)
    };
    let words = kept.map(|word| word.text).skip_while(before);
    words.skip(1).collect()
}

/// Whether a stage sends its output elsewhere than into the call's answer:
/// `cat a > b` shows nothing of `a`; `>&2` is still in the answer.
#[must_use]
pub fn sends_its_output_away(stage: &str) -> bool {
    let away = |text: &str| {
        let is_out = [">", "1>", "&>"].iter().any(|sign| text.starts_with(sign));
        is_out && !text.starts_with(">&") && !text.starts_with("1>&")
    };
    read(stage)
        .iter()
        .any(|word| !word.is_quoted && away(&word.text))
}

/// The files a stage's output goes into, and whether each is only added to.
/// `2>` is a log of the run.
#[must_use]
pub fn written_into(stage: &str, folder: Option<&str>) -> Vec<(String, bool)> {
    let mut files: Vec<(String, bool)> = Vec::new();
    let mut words = stage.split_whitespace();
    while let Some(word) = words.next() {
        let sign = word.trim_start_matches(['1', '&']);
        if !sign.starts_with('>') {
            continue;
        }
        let adds = sign.starts_with(">>");
        let target = match sign.trim_start_matches('>') {
            "" => words.next(),
            rest => Some(rest),
        };
        let file = target.and_then(|target| written_file(target, folder));
        if let Some(file) = file.filter(|file| !files.iter().any(|(held, _)| held == file)) {
            files.push((file, adds));
        }
    }
    files
}

/// The file a word names, for one that is written; none for a switch, for what
/// the shell would still put in, and for a device.
#[must_use]
pub fn written_file(word: &str, folder: Option<&str>) -> Option<String> {
    let word = word.trim_matches(['\'', '"', ',', ';']);
    let is_no_name = word.is_empty() || word.starts_with(['-', '&']);
    if is_no_name || word.contains(['$', '`', '*']) || word.contains("://") {
        return None;
    }
    if !word.contains(['/', '.']) && !word.starts_with('~') {
        return None;
    }
    placed(word, folder).filter(|path| !path.starts_with("/dev/")) // skill-allow: §9-path — a device is never a file anyone wrote
}

/// The whole path of `path` in `folder`; none when the folder is needed and
/// not known.
#[must_use]
pub fn placed(path: &str, folder: Option<&str>) -> Option<String> {
    if path.starts_with(['/', '~']) {
        return Some(normal(path));
    }
    Some(normal(&format!("{}/{path}", folder?)))
}

/// A path without its `.` and `..`, by its text alone.
fn normal(path: &str) -> String {
    let is_whole = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/').filter(|part| !matches!(*part, "" | ".")) {
        if part != ".." {
            parts.push(part);
        } else if parts.last().is_some_and(|last| *last != "..") {
            parts.pop();
        } else if !is_whole {
            parts.push(part);
        }
    }
    let joined = parts.join("/");
    if is_whole {
        format!("/{joined}")
    } else {
        joined
    }
}

/// Where a stage moves the shell: into a folder, or, for a variable, `-` and
/// the home folder, to one the line does not say. None when it moves nothing.
#[must_use]
pub fn moved(stage: &str, folder: Option<&str>) -> Option<Option<String>> {
    let mut words = bare(stage);
    match words.next()? {
        "cd" | "pushd" => {}
        "popd" => return Some(None),
        _ => return None,
    }
    let to = words.find(|word| !word.starts_with('-') || *word == "-");
    let to = to.map(|word| word.trim_matches(['\'', '"']));
    let known = to.filter(|to| *to != "-" && !to.starts_with('~') && !to.contains(['$', '`']));
    Some(known.and_then(|to| placed(to, folder)))
}
