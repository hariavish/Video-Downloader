use std::path::{Component, Path, PathBuf};
use thiserror::Error;
use url::Url;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SecurityError {
    #[error("Link cannot be empty")]
    EmptyUrl,
    #[error("Link contains invalid control characters or whitespace")]
    InvalidCharacters,
    #[error("Links cannot start with '-' (option injection blocked)")]
    OptionInjection,
    #[error("Only http:// and https:// links are allowed")]
    UnsupportedScheme,
    #[error("Invalid URL format: {0}")]
    ParseError(String),
    #[error("URL is missing a valid host")]
    MissingHost,
    #[error("yt-dlp option '{0}' is not in the approved allowlist")]
    DisallowedOption(String),
    #[error("Path '{0}' is outside approved directories")]
    PathOutsideApprovedRoot(String),
    #[error("Opening executable file type '{0}' is blocked for safety")]
    BlockedExecutable(String),
}

const BLOCKED_EXTENSIONS: &[&str] = &[
    "exe", "bat", "cmd", "com", "msi", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "lnk",
    "scr", "cpl", "reg", "hta", "jar", "sh", "zsh", "bash", "command", "tool", "app", "pkg", "dmg",
    "mpkg", "scpt", "osa", "workflow", "dll", "pif",
];

/// Allowlisted extra yt-dlp options (Phase 5 Advanced Mode validates against this list).
/// Program execution, updates, config loading, and arbitrary path overrides are strictly excluded.
const ALLOWED_YTDLP_FLAGS: &[&str] = &[
    "--embed-metadata",
    "--no-embed-metadata",
    "--embed-thumbnail",
    "--no-embed-thumbnail",
    "--embed-chapters",
    "--no-embed-chapters",
    "--sponsorblock-mark",
    "--sponsorblock-remove",
    "--geo-bypass",
    "--force-ipv4",
    "--force-ipv6",
    "--no-check-certificates",
    "--ignore-errors",
    "--sleep-interval",
    "--max-sleep-interval",
];

/// Validates a user-supplied URL: allows only `http` / `https`, blocks leading `-` option
/// injection, whitespace, and control characters.
pub fn validate_download_url(raw: &str) -> Result<Url, SecurityError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SecurityError::EmptyUrl);
    }
    if trimmed.starts_with('-') {
        return Err(SecurityError::OptionInjection);
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(SecurityError::InvalidCharacters);
    }

    let parsed = Url::parse(trimmed).map_err(|e| SecurityError::ParseError(e.to_string()))?;
    match parsed.scheme() {
        "http" | "https" => {}
        _ => return Err(SecurityError::UnsupportedScheme),
    }

    if parsed.host_str().map(str::is_empty).unwrap_or(true) {
        return Err(SecurityError::MissingHost);
    }

    Ok(parsed)
}

/// Sanitizes untrusted media metadata (titles, uploaders, playlist names) so it cannot
/// traverse directories, inject path separators, or produce invalid Windows filenames.
pub fn sanitize_filename_stem(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();

    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let no_dotdot = collapsed.replace("..", "_");
    let trimmed = no_dotdot.trim_matches(['.', ' ']);

    if trimmed.is_empty() || trimmed.chars().all(|c| c == '_') {
        return "video".to_string();
    }

    // Truncate cleanly at char boundary to avoid NTFS MAX_PATH issues.
    let truncated: String = trimmed.chars().take(120).collect();
    let final_stem = truncated.trim_end_matches(['.', ' ']);

    // Guard Windows reserved DOS device names (CON, PRN, AUX, NUL, COM1..9, LPT1..9).
    let upper = final_stem.to_ascii_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );

    if reserved || final_stem.is_empty() {
        format!("_{final_stem}")
    } else {
        final_stem.to_string()
    }
}

/// Normalizes lexical `.` and `..` components without requiring the path to exist yet.
fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    Some(Component::RootDir) | Some(Component::Prefix(_)) | None
                ) {
                    out.pop();
                }
            }
            Component::Normal(s) => out.push(s),
        }
    }
    out
}

/// Resolves the nearest existing ancestor with `canonicalize` (catching symlinks/junctions)
/// and appends the remaining non-existent components lexically.
fn resolve_with_existing_ancestor(path: &Path) -> PathBuf {
    let lex = normalize_lexical(path);
    let mut cur = lex.as_path();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();

    loop {
        if cur.exists() {
            let base = std::fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
            let mut out = base;
            for seg in tail.into_iter().rev() {
                out.push(seg);
            }
            return out;
        }
        match (cur.file_name(), cur.parent()) {
            (Some(name), Some(parent)) => {
                tail.push(name.to_os_string());
                cur = parent;
            }
            _ => return lex,
        }
    }
}

/// Verifies `candidate` is strictly equal to or inside `approved_root`.
/// Prevents sibling-prefix bypasses such as `C:\Videos\Grabber-other` matching `C:\Videos\Grabber`
/// and prevents `..` traversal.
pub fn ensure_path_inside_root(
    candidate: &Path,
    approved_root: &Path,
) -> Result<PathBuf, SecurityError> {
    let norm_cand = resolve_with_existing_ancestor(candidate);
    let norm_root = resolve_with_existing_ancestor(approved_root);

    if cfg!(windows) {
        let cand_lower: Vec<String> = norm_cand
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
            .collect();
        let root_lower: Vec<String> = norm_root
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
            .collect();

        if cand_lower.len() >= root_lower.len() && cand_lower[..root_lower.len()] == root_lower[..]
        {
            return Ok(norm_cand);
        }
    } else if norm_cand.starts_with(&norm_root) {
        return Ok(norm_cand);
    }

    Err(SecurityError::PathOutsideApprovedRoot(
        candidate.display().to_string(),
    ))
}

/// Rejects dangerous executable extensions and macOS `.app` bundle directories before opening any file.
pub fn ensure_safe_to_open(path: &Path) -> Result<(), SecurityError> {
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        let lower = ext.to_ascii_lowercase();
        if BLOCKED_EXTENSIONS.contains(&lower.as_str()) {
            return Err(SecurityError::BlockedExecutable(lower));
        }
    }
    if path
        .to_string_lossy()
        .to_ascii_lowercase()
        .ends_with(".app")
    {
        return Err(SecurityError::BlockedExecutable("app".to_string()));
    }
    Ok(())
}

/// Validates user-supplied extra yt-dlp flags against the approved allowlist.
pub fn validate_ytdlp_extra_args(tokens: &[String]) -> Result<Vec<String>, SecurityError> {
    let mut validated = Vec::with_capacity(tokens.len());
    let mut expect_numeric_value = false;

    for token in tokens {
        let t = token.trim();
        if t.is_empty() {
            continue;
        }
        if expect_numeric_value {
            if t.parse::<f64>().is_ok() {
                validated.push(t.to_string());
                expect_numeric_value = false;
                continue;
            }
            return Err(SecurityError::DisallowedOption(t.to_string()));
        }

        let flag_name = t.split('=').next().unwrap_or(t);
        if !ALLOWED_YTDLP_FLAGS.contains(&flag_name) {
            return Err(SecurityError::DisallowedOption(t.to_string()));
        }
        if (flag_name == "--sleep-interval" || flag_name == "--max-sleep-interval")
            && !t.contains('=')
        {
            expect_numeric_value = true;
        }
        validated.push(t.to_string());
    }

    if expect_numeric_value {
        return Err(SecurityError::DisallowedOption(
            "missing numeric value for sleep interval".to_string(),
        ));
    }

    Ok(validated)
}

/// Builds and validates a non-credential proxy URL from scheme, host, and port.
pub fn validate_proxy_config(scheme: &str, host: &str, port: u16) -> Result<String, SecurityError> {
    let sc = scheme.trim().to_ascii_lowercase();
    if !matches!(sc.as_str(), "http" | "https" | "socks4" | "socks5") {
        return Err(SecurityError::UnsupportedScheme);
    }
    let h = host.trim();
    if h.is_empty()
        || h.contains('@')
        || h.chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '/' || c == '\\')
    {
        return Err(SecurityError::MissingHost);
    }
    if port == 0 {
        return Err(SecurityError::ParseError(
            "Proxy port must be between 1 and 65535".to_string(),
        ));
    }
    let candidate = format!("{sc}://{h}:{port}");
    let _ = Url::parse(&candidate).map_err(|e| SecurityError::ParseError(e.to_string()))?;
    Ok(candidate)
}

/// Validates a custom yt-dlp format expression (`-f`) strictly so shell metacharacters,
/// newlines, quotes, and command substitutions are impossible.
pub fn validate_custom_format_expr(raw: &str) -> Result<String, SecurityError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 200 {
        return Err(SecurityError::DisallowedOption(
            "Custom format expression exceeds 200 characters".to_string(),
        ));
    }
    let valid = trimmed.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(
                c,
                '+' | '/'
                    | '['
                    | ']'
                    | '='
                    | '<'
                    | '>'
                    | '!'
                    | '.'
                    | '-'
                    | '_'
                    | ','
                    | ':'
                    | '*'
                    | '?'
                    | ' '
            )
    });
    if !valid {
        return Err(SecurityError::DisallowedOption(trimmed.to_string()));
    }
    Ok(trimmed.to_string())
}

#[derive(Debug, Clone, Default)]
pub struct OutputTemplateTokens<'a> {
    pub title: &'a str,
    pub uploader: &'a str,
    pub date: &'a str,
    pub video_id: &'a str,
    pub playlist: &'a str,
    pub index: &'a str,
    pub resolution: &'a str,
}

/// Renders an output template (which may include `/` subfolders such as `{playlist}/{index} - {title}`)
/// and sanitizes EVERY path segment independently so untrusted video titles or uploaders
/// can never escape `save_dir` via `..`, drive prefixes, or reserved Windows names.
pub fn render_output_template(
    template: &str,
    tokens: &OutputTemplateTokens<'_>,
) -> (Vec<String>, String) {
    let tpl = if template.trim().is_empty() {
        "{title}"
    } else {
        template.trim()
    };

    let replace_tokens = |seg: &str| -> String {
        seg.replace("{title}", tokens.title)
            .replace(
                "{uploader}",
                if tokens.uploader.is_empty() {
                    "Unknown"
                } else {
                    tokens.uploader
                },
            )
            .replace(
                "{date}",
                if tokens.date.is_empty() {
                    "UnknownDate"
                } else {
                    tokens.date
                },
            )
            .replace(
                "{id}",
                if tokens.video_id.is_empty() {
                    "id"
                } else {
                    tokens.video_id
                },
            )
            .replace(
                "{playlist}",
                if tokens.playlist.is_empty() {
                    "Single Videos"
                } else {
                    tokens.playlist
                },
            )
            .replace(
                "{index}",
                if tokens.index.is_empty() {
                    "0"
                } else {
                    tokens.index
                },
            )
            .replace(
                "{resolution}",
                if tokens.resolution.is_empty() {
                    "best"
                } else {
                    tokens.resolution
                },
            )
    };

    let raw_parts: Vec<&str> = tpl
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect();

    if raw_parts.is_empty() {
        return (Vec::new(), sanitize_filename_stem(tokens.title));
    }

    let mut folder_segments = Vec::new();
    for seg in &raw_parts[..raw_parts.len() - 1] {
        let expanded = replace_tokens(seg);
        let clean = sanitize_filename_stem(&expanded);
        if !clean.is_empty() {
            folder_segments.push(clean);
        }
    }
    let last_expanded = replace_tokens(raw_parts[raw_parts.len() - 1]);
    let file_stem = sanitize_filename_stem(&last_expanded);
    (folder_segments, file_stem)
}

/// Redacts HTTP headers (`Authorization`, `Proxy-Authorization`, `Cookie`, `Set-Cookie`, API keys),
/// Bearer/Basic tokens, URL `user:pass@` userinfo, sensitive query parameters (`token`, `access_token`,
/// `api_key`, `password`, `auth`, `sig`, etc.), CLI secret flags (`--cookies`, `--password`, etc.),
/// and sensitive cookie-file paths across single- or multi-line diagnostic strings.
pub fn redact_secrets(text: &str) -> String {
    let mut lines_out = Vec::new();
    for line in text.split('\n') {
        lines_out.push(redact_line_secrets(line));
    }
    lines_out.join("\n")
}

fn redact_line_secrets(line: &str) -> String {
    // Pass 1: Sensitive HTTP headers (`Authorization:`, `Proxy-Authorization:`, `Cookie:`, `Set-Cookie:`, `X-Api-Key:`, `X-Auth-Token:`)
    let mut work = redact_headers_in_line(line);

    // Pass 2: URL userinfo credentials (`http://user:pass@host`, `socks5://user:pass@host`)
    work = redact_url_userinfo(&work);

    // Pass 3: CLI secret flags (`--cookies <path>`, `--password <val>`, `--video-password <val>`, etc.)
    work = redact_cli_flags(&work);

    // Pass 4: Standalone Bearer / Basic auth tokens (`Bearer <tok>`, `Basic <b64>`)
    work = redact_auth_schemes(&work);

    // Pass 5: Sensitive query / key=value parameters (`token=...`, `api_key=...`, `password=...`, etc.)
    work = redact_sensitive_kv_params(&work);

    // Pass 6: Sensitive cookie file paths (e.g. `cookies.txt` or `secrets\cookies`)
    redact_cookie_file_paths(&work)
}

fn redact_headers_in_line(line: &str) -> String {
    const HEADER_PREFIXES: &[&str] = &[
        "proxy-authorization:",
        "authorization:",
        "set-cookie:",
        "cookie:",
        "x-api-key:",
        "x-auth-token:",
        "\"proxy-authorization\":",
        "\"authorization\":",
        "\"set-cookie\":",
        "\"cookie\":",
        "\"x-api-key\":",
        "\"x-auth-token\":",
    ];
    let lower = line.to_ascii_lowercase();
    for hdr in HEADER_PREFIXES {
        if let Some(pos) = lower.find(hdr) {
            // Ensure start of header or preceded by whitespace / '>' / '"' / '{' / ','
            let valid_boundary = pos == 0
                || matches!(
                    line.as_bytes()[pos - 1],
                    b' ' | b'\t' | b'>' | b'<' | b'"' | b'{' | b',' | b'['
                );
            if valid_boundary {
                let after_colon = pos + hdr.len();
                let tail = line[after_colon..].trim_start();
                if hdr.starts_with('"') && tail.starts_with('"') {
                    // JSON `"authorization": "Bearer secret",` -> preserve structure cleanly
                    let quote_start = line.len() - tail.len();
                    if let Some(rel_end) = tail[1..].find('"') {
                        let mut out = String::with_capacity(line.len());
                        out.push_str(&line[..quote_start]);
                        out.push_str("\"[REDACTED]\"");
                        out.push_str(&tail[rel_end + 2..]);
                        return out;
                    }
                }
                let mut out = String::with_capacity(after_colon + 12);
                out.push_str(&line[..after_colon]);
                out.push_str(" [REDACTED]");
                if line.ends_with('\r') {
                    out.push('\r');
                }
                return out;
            }
        }
    }
    line.to_string()
}

fn redact_url_userinfo(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let lower = input.to_ascii_lowercase();
    while i < input.len() {
        let rest_lower = &lower[i..];
        let is_url_scheme = rest_lower.starts_with("http://")
            || rest_lower.starts_with("https://")
            || rest_lower.starts_with("socks4://")
            || rest_lower.starts_with("socks5://")
            || rest_lower.starts_with("socks://");
        if is_url_scheme {
            let scheme_rel = input[i..].find("://").unwrap();
            let auth_start = i + scheme_rel + 3;
            // Scan authority up to whitespace, '/', '?', '#', '"', '\'', '>', ','
            let mut end_auth = auth_start;
            let bytes = input.as_bytes();
            while end_auth < bytes.len()
                && !matches!(
                    bytes[end_auth],
                    b'/' | b'?' | b'#' | b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'' | b'>' | b','
                )
            {
                end_auth += 1;
            }
            if let Some(rel_at) = input[auth_start..end_auth].rfind('@') {
                let at_abs = auth_start + rel_at;
                out.push_str(&input[i..auth_start]);
                out.push_str("[REDACTED]@");
                out.push_str(&input[at_abs + 1..end_auth]);
                i = end_auth;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_cli_flags(input: &str) -> String {
    const SECRET_FLAGS: &[&str] = &[
        "--cookies",
        "--proxy-password",
        "--video-password",
        "--ap-password",
        "--password",
        "--twofactor",
    ];
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let mut matched_flag = None;
        for flag in SECRET_FLAGS {
            if input[i..].to_ascii_lowercase().starts_with(flag)
                && (i == 0 || bytes[i - 1].is_ascii_whitespace() || bytes[i - 1] == b'"')
            {
                let after = i + flag.len();
                if after == bytes.len()
                    || bytes[after] == b'='
                    || bytes[after].is_ascii_whitespace()
                {
                    matched_flag = Some((*flag, after));
                    break;
                }
            }
        }
        if let Some((_flag, after)) = matched_flag {
            out.push_str(&input[i..after]);
            if after < bytes.len() && bytes[after] == b'=' {
                out.push('=');
                let val_start = after + 1;
                let end = scan_cli_value_end(input, val_start);
                out.push_str("[REDACTED]");
                i = end;
                continue;
            }
            // Skip whitespace then value
            let mut ws_end = after;
            while ws_end < bytes.len() && matches!(bytes[ws_end], b' ' | b'\t') {
                out.push(bytes[ws_end] as char);
                ws_end += 1;
            }
            if ws_end < bytes.len() && !matches!(bytes[ws_end], b'\r' | b'\n') {
                let end = scan_cli_value_end(input, ws_end);
                out.push_str("[REDACTED]");
                i = end;
                continue;
            }
            i = ws_end;
            continue;
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn scan_cli_value_end(input: &str, start: usize) -> usize {
    let bytes = input.as_bytes();
    if start >= bytes.len() {
        return start;
    }
    if bytes[start] == b'"' || bytes[start] == b'\'' {
        let quote = bytes[start];
        let mut idx = start + 1;
        while idx < bytes.len() && bytes[idx] != quote && bytes[idx] != b'\n' {
            idx += 1;
        }
        if idx < bytes.len() && bytes[idx] == quote {
            idx + 1
        } else {
            idx
        }
    } else {
        let mut idx = start;
        while idx < bytes.len() && !bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }
        idx
    }
}

fn redact_auth_schemes(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let lower = input.to_ascii_lowercase();
    while i < input.len() {
        let rest_lower = &lower[i..];
        let scheme = if rest_lower.starts_with("bearer ") {
            Some(6)
        } else if rest_lower.starts_with("basic ") {
            Some(5)
        } else {
            None
        };
        let valid_boundary = i == 0 || !input.as_bytes()[i - 1].is_ascii_alphanumeric();
        if let Some(len) = scheme.filter(|_| valid_boundary) {
            let tok_start = i + len + 1;
            let mut tok_end = tok_start;
            let bytes = input.as_bytes();
            while tok_end < bytes.len()
                && !matches!(
                    bytes[tok_end],
                    b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'' | b',' | b';' | b')' | b'>'
                )
            {
                tok_end += 1;
            }
            if tok_end > tok_start {
                out.push_str(&input[i..tok_start]);
                out.push_str("[REDACTED]");
                i = tok_end;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_sensitive_kv_params(input: &str) -> String {
    const SECRET_KEYS: &[&str] = &[
        "access_token",
        "refresh_token",
        "id_token",
        "x-amz-signature",
        "x-goog-signature",
        "proxy_password",
        "client_secret",
        "session_id",
        "sessionid",
        "api_key",
        "apikey",
        "password",
        "passwd",
        "secret",
        "token",
        "cookie",
        "auth",
        "pwd",
        "sig",
        "sid",
    ];
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        let valid_boundary = i == 0
            || matches!(
                bytes[i - 1],
                b'?' | b'&' | b';' | b' ' | b'\t' | b',' | b'(' | b'[' | b'"' | b'\'' | b'\n'
            );
        if valid_boundary {
            let lower_slice = input[i..].to_ascii_lowercase();
            let mut matched_key = None;
            for key in SECRET_KEYS {
                if lower_slice.starts_with(key) {
                    let sep_pos = i + key.len();
                    if sep_pos < bytes.len() && bytes[sep_pos] == b'=' {
                        matched_key = Some(sep_pos);
                        break;
                    }
                }
            }
            if let Some(eq_pos) = matched_key {
                let val_start = eq_pos + 1;
                let val_end = if val_start < bytes.len()
                    && (bytes[val_start] == b'"' || bytes[val_start] == b'\'')
                {
                    let q = bytes[val_start];
                    let mut idx = val_start + 1;
                    while idx < bytes.len() && bytes[idx] != q && bytes[idx] != b'\n' {
                        idx += 1;
                    }
                    if idx < bytes.len() && bytes[idx] == q {
                        idx + 1
                    } else {
                        idx
                    }
                } else {
                    let mut idx = val_start;
                    while idx < bytes.len()
                        && !matches!(
                            bytes[idx],
                            b'&' | b' '
                                | b'\t'
                                | b'\r'
                                | b'\n'
                                | b'"'
                                | b'\''
                                | b';'
                                | b','
                                | b')'
                                | b'>'
                                | b'}'
                        )
                    {
                        idx += 1;
                    }
                    idx
                };
                if val_end > val_start {
                    out.push_str(&input[i..val_start]);
                    out.push_str("[REDACTED]");
                    i = val_end;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_cookie_file_paths(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for word in input.split_inclusive(char::is_whitespace) {
        let lower = word.to_ascii_lowercase();
        if lower.contains("cookies.txt")
            || lower.contains("secrets\\cookies")
            || lower.contains("secrets/cookies")
        {
            let ws: String = word.chars().filter(|c| c.is_whitespace()).collect();
            out.push_str("[REDACTED_COOKIE_PATH]");
            out.push_str(&ws);
        } else {
            out.push_str(word);
        }
    }
    out
}
