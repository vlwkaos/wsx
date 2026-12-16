//! The check no skill text passes without: nothing sensitive and nothing of this machine.
//! One pure function over a text and a `Context`; the store runs it on every write and again
//! before it serves a skill. A finding names the rule and the line, never the text matched.
//! ref: docs/skills.md "The content check"

use std::fmt;
use std::path::Path;

/// What a text may not hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// `/Users/x/...`, `~/...`, `$HOME`, a Windows drive path, a `file://` URL.
    AbsolutePath,
    /// A path with a `..` segment.
    ParentPath,
    /// This machine's home folder, user name, git identity, host name, project or state folder.
    MachineName,
    Email,
    /// An IP address (loopback aside) or a private host name (`*.ts.net`, `*.local`).
    Address,
    /// A token with a known secret prefix, a private key, a bearer token, a `key=value` with a
    /// value, high entropy, or a URL that carries credentials.
    Secret,
    /// A control, zero-width or bidirectional character.
    Hidden,
    TooLong,
}

impl Rule {
    fn says(self) -> &'static str {
        match self {
            Self::AbsolutePath => "an absolute or home path (write a path relative to the project)",
            Self::ParentPath => "a path with `..` (stay inside the project)",
            Self::MachineName => "a name of this machine, its user or the project's place",
            Self::Email => "an email address",
            Self::Address => "an IP address or a private host name",
            Self::Secret => "something that looks like a secret",
            Self::Hidden => "a hidden or control character",
            Self::TooLong => "more text than `skills.body_bytes` allows",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub field: &'static str,
    pub line: usize,
    pub rule: Rule,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} line {}: {}", self.field, self.line, self.rule.says())
    }
}

/// What is true of this machine and project: text that must not appear in a skill.
#[derive(Debug, Clone, Default)]
pub struct Context {
    /// Folders matched as a substring (the project, its parent, wsx's state, the home).
    paths: Vec<String>,
    /// Names matched as whole words (the user, the git identity, the host).
    words: Vec<String>,
}

const SECRET_WORDS: [&str; 7] = [
    "key",
    "token",
    "secret",
    "password",
    "passwd",
    "credential",
    "apikey",
];
const SECRET_PREFIXES: [&str; 12] = [
    "sk-",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xoxs-",
    "AIza",
];
const ROOT_DIRS: [&str; 22] = [
    "users",
    "home",
    "root",
    "var",
    "tmp",
    "private",
    "volumes",
    "etc",
    "opt",
    "usr",
    "library",
    "applications",
    "mnt",
    "srv",
    "proc",
    "dev",
    "system",
    "bin",
    "sbin",
    "nix",
    "snap",
    "run",
];
const PRIVATE_HOSTS: [&str; 6] = [
    ".ts.net",
    ".local",
    ".lan",
    ".internal",
    ".home.arpa",
    ".corp",
];
const PLACEHOLDERS: [&str; 6] = [
    "your",
    "example",
    "xxx",
    "changeme",
    "redacted",
    "placeholder",
];

impl Context {
    /// The literals of this machine and of the project at `root`.
    pub fn detect(root: &Path) -> Self {
        let mut context = Self::default();
        let mut path = |p: &Path| {
            let text = p.to_string_lossy().trim_end_matches('/').to_string();
            if text.len() > 1 {
                context.paths.push(text.to_lowercase());
            }
        };
        path(root);
        if let Some(parent) = root.parent() {
            path(parent);
        }
        path(&crate::folders::state_dir());
        let home = dirs::home_dir();
        if let Some(home) = &home {
            path(home);
        }
        let mut words = Vec::new();
        words.extend(
            home.as_deref()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned()),
        );
        words.extend(
            ["USER", "LOGNAME"]
                .iter()
                .filter_map(|k| std::env::var(k).ok()),
        );
        words.extend(host_name());
        if let Some(home) = &home {
            words.extend(git_identity(home));
        }
        for word in words {
            context.add_word(&word);
        }
        context
    }

    /// A context of exactly these literals, for a caller that knows them (and the tests).
    pub fn with(paths: &[&str], words: &[&str]) -> Self {
        let mut context = Self {
            paths: paths.iter().map(|p| p.to_lowercase()).collect(),
            words: Vec::new(),
        };
        for word in words {
            context.add_word(word);
        }
        context
    }

    fn add_word(&mut self, word: &str) {
        let word = word.trim().to_lowercase();
        // ^ A short word would hit ordinary prose.
        if word.chars().count() >= 4 && word != "localhost" && !self.words.contains(&word) {
            self.words.push(word);
        }
    }
}

fn host_name() -> Option<String> {
    let mut buffer = [0u8; 256];
    // SAFETY: gethostname writes at most `buffer.len()` bytes into the buffer we own.
    let done = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len() - 1) };
    if done != 0 {
        return None;
    }
    let end = buffer.iter().position(|b| *b == 0)?;
    let name = String::from_utf8_lossy(&buffer[..end]).into_owned();
    Some(name.strip_suffix(".local").unwrap_or(&name).to_string())
}

/// `name` and `email` of the `[user]` section of the owner's git config files.
fn git_identity(home: &Path) -> Vec<String> {
    let files = [
        home.join(".gitconfig"),
        std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| home.join(".config"))
            .join("git/config"),
    ];
    let mut found = Vec::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        let mut user = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                user = line.eq_ignore_ascii_case("[user]");
            } else if user {
                if let Some((key, value)) = line.split_once('=') {
                    if matches!(key.trim(), "name" | "email") {
                        found.push(value.trim().trim_matches('"').to_string());
                    }
                }
            }
        }
    }
    found
}

/// The findings of `text`, which is the `field` of a skill. `max_bytes` of 0 is no limit.
pub fn check(field: &'static str, text: &str, max_bytes: usize, context: &Context) -> Vec<Finding> {
    let mut found = Vec::new();
    if max_bytes > 0 && text.len() > max_bytes {
        found.push(Finding {
            field,
            line: 1,
            rule: Rule::TooLong,
        });
    }
    for (index, line) in text.lines().enumerate() {
        let mut rules = scan_line(line, context);
        rules.dedup();
        for rule in rules {
            found.push(Finding {
                field,
                line: index + 1,
                rule,
            });
        }
    }
    found
}

fn hidden(c: char) -> bool {
    (c.is_control() && c != '\t')
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

fn scan_line(line: &str, context: &Context) -> Vec<Rule> {
    let mut rules = Vec::new();
    let add = |rule: Rule, rules: &mut Vec<Rule>| {
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    };
    if line.chars().any(hidden) {
        add(Rule::Hidden, &mut rules);
    }
    let lower = line.to_lowercase();
    if context.paths.iter().any(|p| lower.contains(p.as_str()))
        || context.words.iter().any(|w| has_word(&lower, w))
    {
        add(Rule::MachineName, &mut rules);
    }
    if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
        add(Rule::Secret, &mut rules);
    }
    let plain = without_urls(line, &mut rules);
    let tokens: Vec<&str> = plain
        .split(|c: char| c.is_whitespace() || "\"'`<>()[]{}|,;".contains(c))
        .filter(|t| !t.is_empty())
        .collect();
    for (index, token) in tokens.iter().enumerate() {
        let token = token.trim_end_matches(['.', '!', '?']);
        scan_token(token, tokens.get(index + 1).copied(), &mut rules);
    }
    rules
}

/// Judge the URLs of `line` and return the line with them blanked.
fn without_urls(line: &str, rules: &mut Vec<Rule>) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("://") {
        let start = rest[..at]
            .rfind(|c: char| !c.is_ascii_alphanumeric() && !"+-.".contains(c))
            .map_or(0, |i| i + 1);
        let scheme = &rest[start..at];
        let after = &rest[at + 3..];
        let end = after
            .find(|c: char| c.is_whitespace() || "\"'`<>()[]{}|".contains(c))
            .unwrap_or(after.len());
        let url = &after[..end];
        let authority = url.split(['/', '?', '#']).next().unwrap_or("");
        let host = authority.rsplit('@').next().unwrap_or("");
        let host = host.split(':').next().unwrap_or("").to_lowercase();
        let mut push = |rule: Rule| {
            if !rules.contains(&rule) {
                rules.push(rule);
            }
        };
        if scheme.eq_ignore_ascii_case("file") {
            push(Rule::AbsolutePath);
        }
        if authority.contains('@') || url.contains('?') {
            push(Rule::Secret);
        }
        if is_address(&host) || PRIVATE_HOSTS.iter().any(|s| host.ends_with(s)) {
            push(Rule::Address);
        }
        out.push_str(&rest[..start]);
        out.push(' ');
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

fn is_address(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    let octets: Vec<u16> = parts
        .iter()
        .filter(|p| !p.is_empty() && p.len() <= 3 && p.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|p| p.parse().ok())
        .collect();
    parts.len() == 4
        && octets.len() == 4
        && octets.iter().all(|o| *o <= 255)
        && octets[0] != 127
        && octets != [0, 0, 0, 0]
}

fn scan_token(token: &str, next: Option<&str>, rules: &mut Vec<Rule>) {
    let mut add = |rule: Rule| {
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    };
    let bytes = token.as_bytes();
    if bytes.len() > 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        add(Rule::AbsolutePath);
    }
    if is_email(token) {
        add(Rule::Email);
    }
    // ^ `key=value`, `path:/x` and `a=/b` are judged piece by piece.
    for part in token.split(['=', ':']).filter(|p| !p.is_empty()) {
        let part = part.trim_end_matches(['.', '!', '?']);
        scan_part(part, &mut add);
    }
    if token.eq_ignore_ascii_case("bearer") && next.is_some_and(|n| n.len() >= 16) {
        add(Rule::Secret);
    }
    if let Some((key, value)) = token.split_once(['=', ':']) {
        let value = if value.is_empty() {
            next.unwrap_or("")
        } else {
            value
        };
        if assigned_secret(key, value) {
            add(Rule::Secret);
        }
    }
}

fn scan_part(part: &str, add: &mut impl FnMut(Rule)) {
    if part == "~"
        || part.starts_with("~/")
        || part.starts_with("$HOME")
        || part.starts_with("${HOME")
    {
        add(Rule::AbsolutePath);
    }
    if part.starts_with('~') && part.len() > 1 && part.as_bytes()[1].is_ascii_alphanumeric() {
        add(Rule::AbsolutePath);
    }
    if let Some(rest) = part.strip_prefix('/') {
        let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        let root = segments
            .first()
            .is_some_and(|s| ROOT_DIRS.contains(&s.to_lowercase().as_str()));
        if segments.len() >= 2 || root {
            add(Rule::AbsolutePath);
        }
    }
    if part.contains('/') && part.split('/').any(|s| s == "..") {
        add(Rule::ParentPath);
    }
    let lower = part.to_lowercase();
    if is_address(part) || PRIVATE_HOSTS.iter().any(|s| lower.ends_with(s)) {
        add(Rule::Address);
    }
    if known_secret(part) {
        add(Rule::Secret);
    }
}

fn is_email(token: &str) -> bool {
    let Some((local, domain)) = token.rsplit_once('@') else {
        return false;
    };
    let domain = domain.trim_end_matches('.');
    let tld = domain.rsplit('.').next().unwrap_or("");
    !local.is_empty()
        && !domain.contains('/')
        && domain.contains('.')
        && tld.len() >= 2
        && tld.bytes().all(|b| b.is_ascii_alphabetic())
}

fn known_secret(part: &str) -> bool {
    let long = |rest: &str| {
        rest.len() >= 16
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    };
    if SECRET_PREFIXES
        .iter()
        .any(|p| part.strip_prefix(p).is_some_and(long))
    {
        return true;
    }
    if part.strip_prefix("AKIA").is_some_and(|r| {
        r.len() == 16
            && r.bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    }) {
        return true;
    }
    if part.starts_with("eyJ") && part.matches('.').count() == 2 && part.len() >= 30 {
        return true;
    }
    entropic(part)
}

/// A long token of random look: letters and digits mixed, not a hex digest, not a path.
fn entropic(part: &str) -> bool {
    if part.len() < 32
        || !part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+_=-".contains(&b))
    {
        return false;
    }
    if part.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let (digits, letters) = (
        part.bytes().filter(u8::is_ascii_digit).count(),
        part.bytes().filter(u8::is_ascii_alphabetic).count(),
    );
    if digits == 0 || letters == 0 {
        return false;
    }
    let mut counts = [0usize; 256];
    part.bytes().for_each(|b| counts[b as usize] += 1);
    let n = part.len() as f64;
    let entropy: f64 = counts
        .iter()
        .filter(|c| **c > 0)
        .map(|c| {
            let p = *c as f64 / n;
            -p * p.log2()
        })
        .sum();
    entropy > 4.0
}

/// `key=value` where the key names a secret and the value is one real-looking word.
fn assigned_secret(key: &str, value: &str) -> bool {
    let key = key
        .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .to_lowercase();
    if !SECRET_WORDS.iter().any(|w| key.contains(w)) {
        return false;
    }
    let value = value.trim_matches(|c: char| !c.is_ascii_alphanumeric() && !"-_+/=".contains(c));
    let lower = value.to_lowercase();
    value.len() >= 8
        && !value.contains(['<', '>', '$', '{', '*'])
        && !PLACEHOLDERS.iter().any(|p| lower.starts_with(p))
        && value.bytes().any(|b| b.is_ascii_digit())
        && value.bytes().any(|b| b.is_ascii_alphabetic())
}
