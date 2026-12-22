//! Версия программы и новый выпуск на GitHub.

use crate::engine::Engine;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Страница последнего выпуска.
pub const PAGE: &str = "https://github.com/kazumacode01-alt/Kazuma-Optimizer/releases/latest";
const API: &str = "https://api.github.com/repos/kazumacode01-alt/Kazuma-Optimizer/releases/latest";

/// «v3.10.2» → [3, 10, 2].
fn numbers(version: &str) -> Option<Vec<u32>> {
    version.trim().trim_start_matches('v').split('.').map(|p| p.parse().ok()).collect()
}

/// Версия последнего выпуска, если она новее этой. Предварительные выпуски GitHub здесь не отдаёт.
pub fn newer(e: &Engine) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(&e.fetch(API, 10)?).ok()?;
    let tag = v["tag_name"].as_str()?;
    (numbers(tag)? > numbers(VERSION)?).then(|| tag.trim_start_matches('v').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_release_is_offered() {
        let mut sb = crate::engine::tests::Sandbox::new();
        let mut latest = |body: &str| {
            sb.e.fakes.insert(format!("url:{API}"), body.into());
            newer(&sb.e)
        };
        assert_eq!(latest(r#"{"tag_name":"v99.10.0"}"#).as_deref(), Some("99.10.0"));
        assert_eq!(latest(&format!(r#"{{"tag_name":"v{VERSION}"}}"#)), None);
        assert_eq!(latest(r#"{"tag_name":"v1.99.9"}"#), None);
        assert_eq!(latest(r#"{"message":"Not Found"}"#), None, "выпусков ещё нет");
        assert!(numbers("3.10.0") > numbers("v3.9.9"), "версии сравниваются числами");
    }
}
