//! Whether there is a newer version of the player. GitHub is asked, once a
//! day at most.

use std::process::Stdio;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub struct Newer {
    /// "3.1.0"
    pub version: String,
    pub link: String,
}

/// The newest version of `repo`, if it is newer than this one.
pub async fn look(repo: &str) -> Option<Newer> {
    let file = crate::system::cache_dir().join("version.json");
    let age = std::fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    if age.is_none_or(|a| a > Duration::from_secs(24 * 3600)) {
        let mut curl = crate::system::async_command("curl");
        curl.args(["--silent", "--fail", "--location", "--proto", "=https", "--max-time", "20", "--max-filesize", "1000000"]).arg(format!("https://api.github.com/repos/{repo}/releases/latest"));
        let out = curl.stdin(Stdio::null()).kill_on_drop(true).output().await.ok()?;
        // (Without a connection, it is asked again the next time.)
        if !out.status.success() {
            return None;
        }
        std::fs::create_dir_all(crate::system::cache_dir()).and_then(|_| std::fs::write(&file, out.stdout)).ok()?;
    }
    newer(&std::fs::read(file).ok()?, env!("CARGO_PKG_VERSION"))
}

fn newer(answer: &[u8], than: &str) -> Option<Newer> {
    let answer: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let (tag, link) = (answer["tag_name"].as_str()?, answer["html_url"].as_str()?);
    let version = tag.trim_start_matches('v');
    let numbers = |v: &str| v.split('.').map(|n| n.parse().ok()).collect::<Option<Vec<u32>>>();
    (link.starts_with("https://github.com/") && numbers(version)? > numbers(than)?).then(|| Newer { version: version.into(), link: link.into() })
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_newer_version_is_told() {
        let told = |tag: &str| super::newer(format!(r#"{{"tag_name":"{tag}","html_url":"https://github.com/a/b/releases/tag/{tag}"}}"#).as_bytes(), "2.9.0").map(|n| n.version);
        assert_eq!(told("v2.10.0").as_deref(), Some("2.10.0"));
        assert_eq!(told("v3.0.0").as_deref(), Some("3.0.0"));
        assert_eq!(told("v2.9.0"), None);
        assert_eq!(told("v2.8.9"), None);
        assert_eq!(told("nightly"), None);
        assert_eq!(super::newer(b"{}", "2.9.0"), None);
    }
}
