//! Web addresses that may be handed to the browser.
//!
//! The app connects to nothing itself. It can ask the device's browser to
//! open an address that is kept in an item, and only one that is plainly a
//! web address: never a file, another app, or a script.

use topdrawer_core::Value;

/// The address to open for what a field holds, if it is a web address.
/// A field of the web address kind may leave off `https://`; any other
/// must spell it out, so that ordinary words are never taken for one.
pub(crate) fn of(value: &Value) -> Option<String> {
    match value {
        Value::Url(text) => web_address(text, true),
        Value::Text(text) => web_address(text, false),
        _ => None,
    }
}

fn web_address(text: &str, bare: bool) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.len() > 2000 || text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    let (scheme, rest, named) = if lower.starts_with("https://") {
        ("https://", &text[8..], true)
    } else if lower.starts_with("http://") {
        ("http://", &text[7..], true)
    } else if bare {
        ("https://", text, false)
    } else {
        return None;
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (place, path) = rest.split_at(end);
    // "bank.example@elsewhere.example" goes to elsewhere: refused.
    if place.contains('@') {
        return None;
    }
    let (host, port) = match place.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (place, None),
    };
    if port.is_some_and(|p| p.is_empty() || p.len() > 5 || !p.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let good = |c: char| c.is_alphanumeric() || c == '-' || c == '.';
    if host.is_empty() || !host.chars().all(good) || host.starts_with(['.', '-']) || host.contains("..") {
        return None;
    }
    // Without "https://" in front, a single word is a word, not a site.
    if !named && !host.contains('.') {
        return None;
    }
    Some(format!("{scheme}{place}{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Option<String> {
        of(&Value::Url(text.into()))
    }

    #[test]
    fn web_addresses_are_opened_and_nothing_else_is() {
        assert_eq!(url("https://www.example.com/login?next=1#top").as_deref(), Some("https://www.example.com/login?next=1#top"));
        assert_eq!(url("example.com").as_deref(), Some("https://example.com"));
        assert_eq!(url("  Example.com/Account ").as_deref(), Some("https://Example.com/Account"));
        assert_eq!(url("http://192.168.1.1:8080/admin").as_deref(), Some("http://192.168.1.1:8080/admin"));
        assert_eq!(url("HTTPS://example.com").as_deref(), Some("https://example.com"));
        assert_eq!(url("http://router").as_deref(), Some("http://router"));
        for bad in [
            "", "router", "the bank site", "javascript:alert(1)", "file:///etc/passwd", "intent://scan/#Intent;end",
            "ftp://example.com", "https://", "https://bank.example@elsewhere.example/", "bank.example@elsewhere.example",
            "example.com:port", "https://exa mple.com", "https://example.com/a\nb", ".example.com", "mailto:a@example.com",
            "tel:0123", "example..com",
        ] {
            assert_eq!(url(bad), None, "{bad:?} should not be opened");
        }
    }

    #[test]
    fn plain_text_must_spell_the_address_out() {
        let text = |t: &str| of(&Value::Text(t.into()));
        assert_eq!(text("https://example.com/help").as_deref(), Some("https://example.com/help"));
        assert_eq!(text("example.com"), None);
        assert_eq!(text("Renewed in May. See https://example.com"), None);
        assert_eq!(of(&Value::Secret("https://example.com".into())), None);
    }
}
