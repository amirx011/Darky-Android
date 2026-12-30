use super::*;
use super::ssh::*;

/// Maximum nesting depth for local `Include` directives. The root file is
/// depth 0; includes from it are depth 1, up to [`MAX_SSH_INCLUDE_DEPTH`].
pub const MAX_SSH_INCLUDE_DEPTH: usize = 4;

/// Strip an OpenSSH inline `#` comment while preserving `#` inside single or
/// double quotes. Backslash-escaped quotes inside double quotes are honored.
pub(super) fn strip_ssh_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        if let Some(active) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' && active == '"' {
                escaped = true;
            } else if ch == active {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '#' => return &line[..index],
            _ => {}
        }
    }
    line
}

/// Split an `ssh_config` value into whitespace-separated words, honoring
/// single and double quotes so paths or patterns may contain spaces.
pub(super) fn split_ssh_words(value: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut has_text = false;
    for ch in value.chars() {
        if let Some(active) = quote {
            if ch == active {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                has_text = true;
            }
            c if c.is_whitespace() => {
                if has_text {
                    words.push(std::mem::take(&mut current));
                    has_text = false;
                }
            }
            c => {
                current.push(c);
                has_text = true;
            }
        }
    }
    if has_text {
        words.push(current);
    }
    words
}

/// Split an `ssh_config` directive into its keyword and value. OpenSSH
/// accepts either whitespace or a single `=` between the keyword and value.
pub(super) fn split_ssh_directive(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    let sep = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let key = line[..sep].trim();
    if key.is_empty() {
        return None;
    }
    let mut rest = line[sep..].trim_start();
    if let Some(after_eq) = rest.strip_prefix('=') {
        rest = after_eq.trim_start();
    }
    Some((key, rest.trim()))
}

#[derive(Default)]
pub(super) struct SshParseState {
    /// Canonical paths currently being parsed, used to break include cycles.
    pub(super) active: std::collections::HashSet<PathBuf>,
}

pub(super) fn ssh_path_key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|dir| dir.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        }
    })
}

pub(super) fn expand_home_path(raw: &str) -> PathBuf {
    if raw == "~" {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home);
        }
    } else if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(raw)
}

pub(super) fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti, mut star, mut mark) = (0usize, 0usize, None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(star_index) = star {
            pi = star_index + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Expand a single include pattern, supporting `*`/`?` wildcards in path
/// component names. Non-wildcard paths are returned as-is so a missing file
/// is simply skipped by the caller.
pub(super) fn expand_ssh_glob(pattern: &Path) -> Vec<PathBuf> {
    use std::path::Component;
    let text = pattern.to_string_lossy();
    if !text.contains('*') && !text.contains('?') {
        return vec![pattern.to_path_buf()];
    }
    let mut paths = vec![PathBuf::new()];
    let components: Vec<_> = pattern.components().collect();
    let component_count = components.len();
    for (index, component) in components.into_iter().enumerate() {
        let is_last = index + 1 == component_count;
        match component {
            Component::RootDir => {
                for path in &mut paths {
                    path.push(std::path::MAIN_SEPARATOR.to_string());
                }
            }
            Component::CurDir => {}
            Component::ParentDir => {
                for path in &mut paths {
                    path.push("..");
                }
            }
            Component::Prefix(prefix) => {
                for path in &mut paths {
                    path.push(prefix.as_os_str());
                }
            }
            Component::Normal(part) => {
                let part_text = part.to_string_lossy();
                if !part_text.contains('*') && !part_text.contains('?') {
                    for path in &mut paths {
                        path.push(part);
                    }
                    continue;
                }
                let mut next = Vec::new();
                for base in &paths {
                    let dir = if base.as_os_str().is_empty() {
                        Path::new(".")
                    } else {
                        base.as_path()
                    };
                    let Ok(entries) = fs::read_dir(dir) else {
                        continue;
                    };
                    let mut names: Vec<_> = entries
                        .filter_map(|entry| entry.ok())
                        .filter_map(|entry| entry.file_name().into_string().ok())
                        .filter(|name| wildcard_match(&part_text, name))
                        .collect();
                    names.sort();
                    for name in names {
                        let candidate = base.join(name);
                        let matches_kind = if is_last {
                            candidate.is_file()
                        } else {
                            candidate.is_dir()
                        };
                        if matches_kind {
                            next.push(candidate);
                        }
                    }
                }
                paths = next;
                if paths.is_empty() {
                    return Vec::new();
                }
            }
        }
    }
    paths.sort();
    paths
}

pub(super) fn ssh_include_targets(value: &str, base_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut targets = Vec::new();
    for word in split_ssh_words(value) {
        let mut path = expand_home_path(&word);
        if path.is_relative() {
            if let Some(dir) = base_dir {
                path = dir.join(path);
            }
        }
        targets.extend(expand_ssh_glob(&path));
    }
    targets
}

/// Parse `Host` entries from an OpenSSH client configuration. Wildcard
/// patterns and negations are skipped because they are not concrete targets.
/// As in OpenSSH, the first obtained value for each option wins, including
/// across repeated stanzas for the same host.
///
/// Local `Include` directives are followed relative to `source` (or the
/// current working directory for raw text) up to [`MAX_SSH_INCLUDE_DEPTH`],
/// with cycle detection so self-referential configs terminate safely.
pub fn parse_ssh_config(raw: &str) -> Vec<SshHost> {
    parse_ssh_config_at(raw, None)
}

/// Parse raw `ssh_config` text whose `Include` paths are relative to `source`.
pub fn parse_ssh_config_with_path(raw: &str, source: &Path) -> Vec<SshHost> {
    let mut state = SshParseState::default();
    state.active.insert(ssh_path_key(source));
    let mut hosts = Vec::new();
    let mut current = Vec::new();
    parse_ssh_config_text(raw, Some(source), 0, &mut state, &mut hosts, &mut current);
    hosts
}

pub(super) fn parse_ssh_config_at(raw: &str, source: Option<&Path>) -> Vec<SshHost> {
    let mut state = SshParseState::default();
    if let Some(source) = source {
        state.active.insert(ssh_path_key(source));
    }
    let mut hosts = Vec::new();
    let mut current = Vec::new();
    parse_ssh_config_text(raw, source, 0, &mut state, &mut hosts, &mut current);
    hosts
}

/// Read and parse an `ssh_config` file, following local `Include` directives.
pub fn parse_ssh_config_file(path: &Path) -> Vec<SshHost> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_ssh_config_with_path(&raw, path)
}

pub(super) fn parse_ssh_config_text(
    raw: &str,
    source: Option<&Path>,
    depth: usize,
    state: &mut SshParseState,
    hosts: &mut Vec<SshHost>,
    current: &mut Vec<usize>,
) {
    let base_dir = source.and_then(Path::parent);
    for line in raw.lines() {
        let line = strip_ssh_comment(line).trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = split_ssh_directive(line) else {
            continue;
        };
        let key = key.to_ascii_lowercase();
        if key == "include" {
            if depth >= MAX_SSH_INCLUDE_DEPTH {
                continue;
            }
            for target in ssh_include_targets(value, base_dir) {
                let key_path = ssh_path_key(&target);
                if state.active.contains(&key_path) {
                    continue;
                }
                let Ok(included) = fs::read_to_string(&target) else {
                    continue;
                };
                state.active.insert(key_path.clone());
                parse_ssh_config_text(
                    &included,
                    Some(&target),
                    depth + 1,
                    state,
                    hosts,
                    current,
                );
                state.active.remove(&key_path);
            }
            continue;
        }
        let words = split_ssh_words(value);
        let scalar = if words.len() == 1 {
            words[0].clone()
        } else {
            value.trim_matches('"').trim_matches('\'').to_string()
        };
        match key.as_str() {
            "host" => {
                current.clear();
                for alias in words {
                    if alias.is_empty()
                        || alias.contains('*')
                        || alias.contains('?')
                        || alias.starts_with('!')
                    {
                        continue;
                    }
                    let index = match hosts.iter().position(|host| host.name == alias) {
                        Some(index) => index,
                        None => {
                            hosts.push(SshHost {
                                name: alias,
                                ..SshHost::default()
                            });
                            hosts.len() - 1
                        }
                    };
                    if !current.contains(&index) {
                        current.push(index);
                    }
                }
            }
            "hostname" => {
                for &index in current.iter() {
                    let host = &mut hosts[index];
                    if host.hostname.is_none() {
                        host.hostname = Some(scalar.clone());
                    }
                }
            }
            "user" => {
                for &index in current.iter() {
                    let host = &mut hosts[index];
                    if host.user.is_none() {
                        host.user = Some(scalar.clone());
                    }
                }
            }
            "port" => {
                if let Ok(port) = scalar.parse::<u16>() {
                    if port > 0 {
                        for &index in current.iter() {
                            let host = &mut hosts[index];
                            if host.port.is_none() {
                                host.port = Some(port);
                            }
                        }
                    }
                }
            }
            "identityfile" => {
                for &index in current.iter() {
                    let host = &mut hosts[index];
                    if host.identity_file.is_none() {
                        host.identity_file = Some(scalar.clone());
                    }
                }
            }
            _ => {}
        }
    }
}

pub fn ssh_config_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".ssh/config"))
}

pub fn load_ssh_hosts() -> Vec<SshHost> {
    ssh_config_path()
        .map(|path| parse_ssh_config_file(&path))
        .unwrap_or_default()
}
