//! Minimal blocking JSON HTTP client used by the integrations (ureq 3).

use anyhow::{anyhow, Result};
use base64::Engine as _;
use serde_json::Value;
use std::time::Duration;

/// HTTP error with the status code (downcast from `anyhow::Error` with [`status_of`]).
#[derive(Debug)]
pub struct HttpError {
    pub status: u16,
    pub message: String,
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (HTTP {})", self.message, self.status)
    }
}

impl std::error::Error for HttpError {}

/// Status code of a failed request, if the error came from an HTTP response.
pub fn status_of(e: &anyhow::Error) -> Option<u16> {
    e.downcast_ref::<HttpError>().map(|h| h.status)
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paging {
    /// JSON array body + `Link: <..>; rel="next"` header (GitHub, GitLab)
    LinkHeader,
    /// `{ values: [], next: "url" }` (Bitbucket Cloud)
    Bitbucket,
    /// `{ values: [], isLastPage, nextPageStart }` (Bitbucket Server)
    BitbucketServer,
    /// `{ value: [] }` + `x-ms-continuationtoken` header (Azure DevOps)
    Azure,
}

#[derive(Clone)]
pub struct Http {
    agent: ureq::Agent,
    base: String,
    headers: Vec<(String, String)>,
    query: Vec<(String, String)>,
    secrets: Vec<String>,
}

impl Http {
    fn agent(insecure: bool) -> ureq::Agent {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .proxy(ureq::Proxy::try_from_env())
            // system trust store: works behind TLS-inspecting corporate proxies and with
            // company certificate authorities installed on the machine
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                    .disable_verification(insecure)
                    .build(),
            )
            .user_agent("FalconGit")
            // redirects are followed by `send`, which keeps the token on the same server
            // (ureq would drop it) and repairs a lost sub-path (server behind a reverse proxy)
            .max_redirects(0)
            .build()
            .into()
    }

    pub fn new(base: &str) -> Self {
        Self {
            agent: Self::agent(false),
            base: base.trim_end_matches('/').to_string(),
            headers: vec![("Accept".into(), "application/json".into())],
            query: Vec::new(),
            secrets: Vec::new(),
        }
    }

    /// Accepts any TLS certificate (self-signed servers whose authority is not installed):
    /// only when the user enabled it for the account.
    pub fn insecure_tls(mut self, on: bool) -> Self {
        if on {
            self.agent = Self::agent(true);
        }
        self
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn header(mut self, key: &str, value: &str) -> Self {
        self.headers.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
        self.headers.push((key.to_string(), value.to_string()));
        self
    }

    /// Marks a string as secret: it is redacted from error messages.
    pub fn secret(mut self, s: &str) -> Self {
        if !s.is_empty() {
            self.secrets.push(s.to_string());
        }
        self
    }

    pub fn bearer(self, token: &str) -> Self {
        self.secret(token).header("Authorization", &format!("Bearer {token}"))
    }

    pub fn basic(self, user: &str, pass: &str) -> Self {
        let enc = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
        self.secret(pass).secret(&enc).header("Authorization", &format!("Basic {enc}"))
    }

    /// Query parameter appended to every relative request (e.g. Trello key/token).
    pub fn query_param(mut self, key: &str, value: &str) -> Self {
        self.query.push((key.to_string(), value.to_string()));
        self
    }

    fn is_absolute(path: &str) -> bool {
        path.starts_with("http://") || path.starts_with("https://")
    }

    pub fn url(&self, path: &str) -> String {
        if Self::is_absolute(path) {
            return path.to_string();
        }
        let sep = if path.starts_with('/') || path.is_empty() { "" } else { "/" };
        let mut u = format!("{}{}{}", self.base, sep, path);
        if !self.query.is_empty() {
            let pairs: Vec<(&str, &str)> = self.query.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            u.push(if u.contains('?') { '&' } else { '?' });
            u.push_str(&qs(&pairs));
        }
        u
    }

    fn redact(&self, s: &str) -> String {
        let mut out = s.to_string();
        for sec in &self.secrets {
            if sec.len() >= 4 {
                out = out.replace(sec.as_str(), "***");
            }
        }
        out
    }

    fn with_headers<B>(&self, mut rb: ureq::RequestBuilder<B>, with_auth: bool) -> ureq::RequestBuilder<B> {
        for (k, v) in &self.headers {
            // credentials stay on the configured server
            if !with_auth && (k.eq_ignore_ascii_case("authorization") || k.eq_ignore_ascii_case("private-token") || self.secrets.iter().any(|s| v.contains(s.as_str()))) {
                continue;
            }
            rb = rb.header(k.as_str(), v.as_str());
        }
        rb
    }

    fn call(&self, method: &str, url: &str, body: Option<String>, content_type: &str, with_auth: bool) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        match method {
            "GET" => self.with_headers(self.agent.get(url), with_auth).call(),
            "DELETE" => self.with_headers(self.agent.delete(url), with_auth).call(),
            _ => {
                let rb = match method {
                    "POST" => self.agent.post(url),
                    "PUT" => self.agent.put(url),
                    _ => self.agent.patch(url),
                };
                let rb = self.with_headers(rb, with_auth);
                match body {
                    Some(b) => rb.content_type(content_type).send(b),
                    None => rb.send_empty(),
                }
            }
        }
    }

    /// Performs a request (following up to 5 redirects). Non-2xx statuses are turned into [`HttpError`].
    pub fn send(&self, method: &str, path: &str, body: Option<String>, content_type: &str) -> Result<Response> {
        if !matches!(method, "GET" | "DELETE" | "POST" | "PUT" | "PATCH") {
            return Err(anyhow!("unsupported HTTP method {method}"));
        }
        let first = self.url(path);
        let shown = first.split('?').next().unwrap_or(&first).to_string();
        let origin = url::Url::parse(&first).ok();
        let mut url = first.clone();
        let mut verb = method.to_string();
        let mut body = body;
        let mut redirected: Option<String> = None;
        let mut hops = 0;
        let (status, headers, text) = loop {
            let target = url::Url::parse(&url).ok();
            // the token is only sent to the configured server, and never downgraded to plain http
            let with_auth = match (&origin, &target) {
                (Some(o), Some(t)) => o.host_str() == t.host_str() && !(o.scheme() == "https" && t.scheme() == "http"),
                _ => hops == 0,
            };
            let mut resp = self
                .call(&verb, &url, body.clone(), content_type, with_auth)
                .map_err(|e| anyhow!("{method} {shown}: network error: {}", self.redact(&e.to_string())))?;
            let status = resp.status().as_u16();
            let headers: Vec<(String, String)> = resp
                .headers()
                .iter()
                .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or_default().to_string()))
                .collect();
            if matches!(status, 301 | 302 | 303 | 307 | 308) && hops < 5 {
                let location = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("location")).map(|(_, v)| v.clone());
                if let Some(next) = location.and_then(|l| redirect_target(&self.base, &url, &l)) {
                    hops += 1;
                    if status == 303 || (matches!(status, 301 | 302) && verb != "GET") {
                        verb = "GET".into();
                        body = None;
                    }
                    redirected = Some(next.split('?').next().unwrap_or(&next).to_string());
                    url = next;
                    continue;
                }
            }
            let text = resp.body_mut().with_config().limit(64 * 1024 * 1024).read_to_string().unwrap_or_default();
            break (status, headers, text);
        };
        let body = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or_else(|_| Value::String(text.clone()))
        };
        if !(200..300).contains(&status) {
            let detail = extract_error(&body).unwrap_or_else(|| {
                let t = strip_html(&text);
                let t = t.trim();
                if t.is_empty() {
                    status_text(status).to_string()
                } else {
                    t.chars().take(300).collect()
                }
            });
            let via = redirected.map(|r| format!(" (redirected to {r})")).unwrap_or_default();
            return Err(HttpError { status, message: self.redact(&format!("{method} {shown}{via} failed: {detail}")) }.into());
        }
        Ok(Response { status, headers, body })
    }

    pub fn get_full(&self, path: &str) -> Result<Response> {
        self.send("GET", path, None, "")
    }

    pub fn get(&self, path: &str) -> Result<Value> {
        Ok(self.send("GET", path, None, "")?.body)
    }

    pub fn get_t<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        Ok(serde_json::from_value(self.get(path)?)?)
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<Value> {
        Ok(self.send("POST", path, Some(body.to_string()), "application/json")?.body)
    }

    pub fn post_empty(&self, path: &str) -> Result<Value> {
        Ok(self.send("POST", path, None, "")?.body)
    }

    pub fn put(&self, path: &str, body: &Value) -> Result<Value> {
        Ok(self.send("PUT", path, Some(body.to_string()), "application/json")?.body)
    }

    pub fn put_empty(&self, path: &str) -> Result<Value> {
        Ok(self.send("PUT", path, None, "")?.body)
    }

    pub fn patch(&self, path: &str, body: &Value) -> Result<Value> {
        Ok(self.send("PATCH", path, Some(body.to_string()), "application/json")?.body)
    }

    pub fn delete(&self, path: &str) -> Result<Value> {
        Ok(self.send("DELETE", path, None, "")?.body)
    }

    /// Sends a JSON body with a custom content type (e.g. `application/json-patch+json`).
    pub fn send_typed(&self, method: &str, path: &str, body: &Value, content_type: &str) -> Result<Value> {
        Ok(self.send(method, path, Some(body.to_string()), content_type)?.body)
    }

    /// GETs every page of a collection (up to `max` items).
    pub fn get_paged(&self, path: &str, paging: Paging, max: usize) -> Result<Vec<Value>> {
        let mut out: Vec<Value> = Vec::new();
        let mut next = Some(path.to_string());
        let mut pages = 0;
        while let Some(p) = next.take() {
            pages += 1;
            if pages > 100 {
                break;
            }
            let r = self.send("GET", &p, None, "")?;
            match paging {
                Paging::LinkHeader => {
                    if let Some(a) = r.body.as_array() {
                        out.extend(a.iter().cloned());
                    }
                    next = r.header("link").and_then(parse_link_next);
                }
                Paging::Bitbucket => {
                    if let Some(a) = r.body["values"].as_array() {
                        out.extend(a.iter().cloned());
                    }
                    next = r.body["next"].as_str().map(|s| s.to_string());
                }
                Paging::BitbucketServer => {
                    if let Some(a) = r.body["values"].as_array() {
                        out.extend(a.iter().cloned());
                    }
                    let last = r.body["isLastPage"].as_bool().unwrap_or(true);
                    if !last {
                        if let Some(start) = r.body["nextPageStart"].as_u64() {
                            next = Some(set_query_param(path, "start", &start.to_string()));
                        }
                    }
                }
                Paging::Azure => {
                    if let Some(a) = r.body["value"].as_array() {
                        out.extend(a.iter().cloned());
                    }
                    if let Some(tok) = r.header("x-ms-continuationtoken").filter(|t| !t.is_empty()) {
                        next = Some(set_query_param(path, "continuationToken", tok));
                    }
                }
            }
            if out.len() >= max {
                out.truncate(max);
                break;
            }
        }
        Ok(out)
    }
}

fn status_text(status: u16) -> &'static str {
    match status {
        400 => "Bad request",
        401 => "Unauthorized — check the access token",
        403 => "Forbidden — the token lacks the required permissions",
        404 => "Not found",
        409 => "Conflict",
        410 => "Gone",
        422 => "Unprocessable entity",
        429 => "Rate limited",
        500..=599 => "Server error",
        _ => "Request failed",
    }
}

/// Extracts a human readable error message from common API error bodies.
fn extract_error(body: &Value) -> Option<String> {
    let nonempty = |s: String| if s.trim().is_empty() { None } else { Some(s) };
    match body {
        Value::Object(o) => {
            // GitHub: message + errors[].message ; GitLab: message (string|object|array)
            if let Some(m) = o.get("message") {
                let mut msg = match m {
                    Value::String(s) => s.clone(),
                    Value::Null => String::new(),
                    other => flatten(other),
                };
                if let Some(errs) = o.get("errors").and_then(|e| e.as_array()) {
                    let extra: Vec<String> = errs
                        .iter()
                        .map(|e| if e.is_string() { s(e) } else if e["message"].is_string() { s(&e["message"]) } else { flatten(e) })
                        .filter(|x| !x.is_empty())
                        .collect();
                    if !extra.is_empty() {
                        msg = format!("{msg}: {}", extra.join("; "));
                    }
                }
                if let Some(m) = nonempty(msg) {
                    return Some(m);
                }
            }
            // Bitbucket Cloud: { error: { message, detail } } ; OAuth: error_description
            if let Some(e) = o.get("error") {
                match e {
                    Value::String(s) => {
                        let d = o.get("error_description").map(self::s).unwrap_or_default();
                        return nonempty(if d.is_empty() { s.clone() } else { format!("{s}: {d}") });
                    }
                    Value::Object(_) => {
                        let m = s(&e["message"]);
                        let d = if e["detail"].is_string() { s(&e["detail"]) } else { String::new() };
                        return nonempty(if d.is_empty() { m } else { format!("{m}: {d}") });
                    }
                    _ => {}
                }
            }
            // Jira: errorMessages[] + errors{}
            let mut parts: Vec<String> = Vec::new();
            if let Some(a) = o.get("errorMessages").and_then(|a| a.as_array()) {
                parts.extend(a.iter().map(s).filter(|x| !x.is_empty()));
            }
            if let Some(Value::Object(errs)) = o.get("errors") {
                parts.extend(errs.iter().map(|(k, v)| format!("{k}: {}", s(v))));
            }
            // Bitbucket Server: errors[{message}]
            if let Some(a) = o.get("errors").and_then(|a| a.as_array()) {
                parts.extend(a.iter().map(|e| s(&e["message"])).filter(|x| !x.is_empty()));
            }
            if !parts.is_empty() {
                return Some(parts.join("; "));
            }
            // Azure: { message, typeKey } handled above; fall back to "value.Message"
            o.get("Message").map(s).and_then(nonempty)
        }
        Value::String(t) => {
            let t = strip_html(t);
            nonempty(t.trim().chars().take(300).collect())
        }
        _ => None,
    }
}

fn flatten(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(flatten).collect::<Vec<_>>().join("; "),
        Value::Object(o) => o.iter().map(|(k, v)| format!("{k} {}", flatten(v))).collect::<Vec<_>>().join("; "),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Parses an RFC 5988 `Link` header and returns the `rel="next"` URL.
/// Where a redirect leads. A server behind a reverse proxy under a sub-path (`http://host/gitea`)
/// may answer with a location that lost it (`/api/v1/...` for `/gitea/api/v1/...`): it is put back.
pub fn redirect_target(base: &str, current: &str, location: &str) -> Option<String> {
    let cur = url::Url::parse(current).ok()?;
    let mut next = cur.join(location.trim()).ok()?;
    let base = url::Url::parse(base).ok()?;
    if next.host_str() == base.host_str() {
        let segs: Vec<&str> = base.path().split('/').filter(|s| !s.is_empty()).collect();
        let full = format!("/{}", segs.join("/"));
        let path = next.path().to_string();
        let under = |prefix: &str| path == prefix || path.starts_with(&format!("{prefix}/"));
        if segs.len() > 1 && !under(&full) {
            if let Some(k) = (1..segs.len()).find(|k| under(&format!("/{}", segs[*k..].join("/")))) {
                next.set_path(&format!("/{}{path}", segs[..k].join("/")));
            }
        }
    }
    Some(next.to_string())
}

pub fn parse_link_next(h: &str) -> Option<String> {
    for part in h.split(',') {
        let mut segs = part.split(';');
        let url = segs.next()?.trim();
        if segs.any(|p| {
            let p = p.trim();
            p == "rel=\"next\"" || p == "rel=next"
        }) {
            return Some(url.trim_start_matches('<').trim_end_matches('>').to_string());
        }
    }
    None
}

/// Replaces (or adds) a query parameter in a path / URL.
pub fn set_query_param(path: &str, key: &str, value: &str) -> String {
    let (base, query) = path.split_once('?').unwrap_or((path, ""));
    let mut pairs: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
        .filter(|(k, _)| k != key)
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    pairs.push((key.to_string(), value.to_string()));
    let refs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    format!("{base}?{}", qs(&refs))
}

/// Builds an url-encoded query string.
pub fn qs(pairs: &[(&str, &str)]) -> String {
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        s.append_pair(k, v);
    }
    s.finish()
}

/// Percent-encodes a single path segment.
pub fn enc(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for b in seg.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// JSON value as string (numbers / bools converted, null → empty).
pub fn s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

pub fn u(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0)
}

pub fn b(v: &Value) -> bool {
    v.as_bool().unwrap_or(false)
}

pub fn arr(v: &Value) -> &[Value] {
    v.as_array().map(|a| a.as_slice()).unwrap_or(&[])
}

/// Unix seconds → ISO-8601 UTC timestamp.
pub fn iso_from_epoch_secs(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// Epoch milliseconds (JSON number) → ISO-8601, empty when missing.
pub fn iso_from_epoch_ms(v: &Value) -> String {
    match v.as_i64() {
        Some(ms) => iso_from_epoch_secs(ms / 1000),
        None => s(v),
    }
}

/// Very small HTML → text conversion (for Azure work item descriptions, error pages).
pub fn strip_html(html: &str) -> String {
    if !html.contains('<') && !html.contains('&') {
        return html.to_string();
    }
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for ch in html.chars() {
        match ch {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let t = tag.trim_start_matches('/').to_ascii_lowercase();
                let name = t.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or_default();
                if matches!(name, "br" | "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4") && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            _ if in_tag => tag.push(ch),
            _ => out.push(ch),
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_header() {
        let h = r#"<https://api.github.com/user/repos?page=2>; rel="next", <https://api.github.com/user/repos?page=5>; rel="last""#;
        assert_eq!(parse_link_next(h).unwrap(), "https://api.github.com/user/repos?page=2");
        assert!(parse_link_next(r#"<https://x?page=1>; rel="prev""#).is_none());
    }

    #[test]
    fn query_params() {
        assert_eq!(set_query_param("/repos?limit=100&start=0", "start", "25"), "/repos?limit=100&start=25");
        assert_eq!(enc("group/sub repo"), "group%2Fsub%20repo");
    }

    #[test]
    fn epoch() {
        assert_eq!(iso_from_epoch_secs(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_from_epoch_secs(1_700_000_000), "2023-11-14T22:13:20Z");
    }

    #[test]
    fn errors() {
        let v: Value = serde_json::from_str(r#"{"message":"Validation Failed","errors":[{"message":"A pull request already exists"}]}"#).unwrap();
        assert_eq!(extract_error(&v).unwrap(), "Validation Failed: A pull request already exists");
        let v: Value = serde_json::from_str(r#"{"errorMessages":["Issue does not exist"],"errors":{}}"#).unwrap();
        assert_eq!(extract_error(&v).unwrap(), "Issue does not exist");
        let v: Value = serde_json::from_str(r#"{"type":"error","error":{"message":"Bad","detail":"why"}}"#).unwrap();
        assert_eq!(extract_error(&v).unwrap(), "Bad: why");
        assert_eq!(strip_html("<p>a &amp; b</p><br>c"), "a & b\nc");
    }

    #[test]
    fn redirects() {
        let base = "http://host.corp/gitea/api/v1";
        let cur = "http://host.corp/gitea/api/v1/repos/A/B/pulls?limit=50";
        // location that lost the sub-path of the reverse proxy
        assert_eq!(redirect_target(base, cur, "/api/v1/repos/A/C/pulls?limit=50").unwrap(), "http://host.corp/gitea/api/v1/repos/A/C/pulls?limit=50");
        // correct locations are kept
        assert_eq!(redirect_target(base, cur, "/gitea/api/v1/repos/A/C/pulls").unwrap(), "http://host.corp/gitea/api/v1/repos/A/C/pulls");
        assert_eq!(redirect_target(base, cur, "https://host.corp/gitea/api/v1/x").unwrap(), "https://host.corp/gitea/api/v1/x");
        assert_eq!(redirect_target(base, cur, "https://other.corp/api/v1/x").unwrap(), "https://other.corp/api/v1/x");
        assert_eq!(redirect_target("https://api.github.com", "https://api.github.com/repos/a/b", "/repositories/1").unwrap(), "https://api.github.com/repositories/1");
    }

    /// A server behind a sub-path redirects with a location that lost it: the request must
    /// reach the right URL with the token.
    #[test]
    fn follows_redirect_with_token() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for _ in 0..2 {
                let (mut c, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = c.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let line = req.lines().next().unwrap_or_default().to_string();
                let auth = req.lines().any(|l| l.to_ascii_lowercase().starts_with("authorization: token secret-token"));
                seen.push((line.clone(), auth));
                let resp = if line.starts_with("GET /gitea/api/v1/repos/old/app ") {
                    "HTTP/1.1 301 Moved Permanently\r\nLocation: /api/v1/repos/team/app\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                } else if line.starts_with("GET /gitea/api/v1/repos/team/app ") && auth {
                    let b = r#"{"full_name":"team/app"}"#;
                    format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len())
                } else {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                };
                c.write_all(resp.as_bytes()).unwrap();
            }
            seen
        });
        let http = Http::new(&format!("http://127.0.0.1:{port}/gitea/api/v1")).secret("secret-token").header("Authorization", "token secret-token");
        let v = http.get("/repos/old/app").unwrap();
        assert_eq!(v["full_name"], "team/app");
        let seen = server.join().unwrap();
        assert_eq!(seen.len(), 2);
        assert!(seen.iter().all(|(_, auth)| *auth), "{seen:?}");
    }
}
