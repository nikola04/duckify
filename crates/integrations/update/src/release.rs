//! Releases on GitHub: which one is the latest, and its files.

use crate::UpdateError;
use semver::Version;
use serde::Deserialize;

const LATEST: &str = "https://api.github.com/repos/nikola04/duckify/releases/latest";
const RELEASES: &str = "https://github.com/nikola04/duckify/releases";
const MAX_ANSWER: usize = 2 * 1024 * 1024;
const MAX_MANIFEST: usize = 64 * 1024;
const MAX_PACKAGE: usize = 300 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Release {
    pub version: Version,
    tag: String,
    files: Vec<String>,
    /// Address that the page and the files are under.
    base: String,
}

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

/// `source`: see `UpdateConfig::source`.
pub(crate) async fn latest(
    client: &reqwest::Client,
    source: Option<&str>,
) -> Result<Release, UpdateError> {
    let (latest, base) = match source {
        Some(s) => (format!("{s}/latest.json"), s),
        None => (LATEST.to_owned(), RELEASES),
    };
    let request = client
        .get(latest)
        .header("Accept", "application/vnd.github+json");
    let bytes = read(request, MAX_ANSWER, |_| ()).await?;
    let answer = serde_json::from_slice(&bytes).map_err(|e| UpdateError::Answer(e.to_string()))?;
    Release::from_answer(answer, base)
}

fn version(s: &str) -> Result<Version, UpdateError> {
    Version::parse(s).map_err(|e| UpdateError::Answer(format!("version {s:?}: {e}")))
}

impl Release {
    fn from_answer(answer: Answer, base: &str) -> Result<Self, UpdateError> {
        let tag = answer.tag_name;
        Ok(Self {
            version: version(tag.strip_prefix('v').unwrap_or(&tag))?,
            files: answer.assets.into_iter().map(|a| a.name).collect(),
            tag,
            base: base.to_owned(),
        })
    }

    pub fn newer_than(&self, current: &str) -> Result<bool, UpdateError> {
        Ok(self.version > version(current)?)
    }

    pub fn page(&self) -> String {
        format!("{}/tag/{}", self.base, self.tag)
    }

    /// The names carry the version, so a signed manifest is good for one release only.
    pub fn package_name(&self) -> String {
        let end = if cfg!(windows) {
            "windows-x64.zip"
        } else {
            "macos.dmg"
        };
        format!("Duckify-{}-{end}", self.tag)
    }

    fn manifest_name(&self) -> String {
        format!("Duckify-{}-update.txt", self.tag)
    }

    fn signature_name(&self) -> String {
        format!("{}.sig", self.manifest_name())
    }

    /// Has everything that is needed to verify and install it.
    pub fn installable(&self) -> bool {
        let names = [
            self.package_name(),
            self.manifest_name(),
            self.signature_name(),
        ];
        names.iter().all(|n| self.files.contains(n))
    }

    pub async fn manifest(&self, client: &reqwest::Client) -> Result<Vec<u8>, UpdateError> {
        self.file(client, &self.manifest_name(), MAX_MANIFEST, |_| ())
            .await
    }

    pub async fn signature(&self, client: &reqwest::Client) -> Result<Vec<u8>, UpdateError> {
        self.file(client, &self.signature_name(), MAX_MANIFEST, |_| ())
            .await
    }

    /// `progress` gets 0..=100.
    pub async fn package(
        &self,
        client: &reqwest::Client,
        progress: impl Fn(u8),
    ) -> Result<Vec<u8>, UpdateError> {
        self.file(client, &self.package_name(), MAX_PACKAGE, progress)
            .await
    }

    async fn file(
        &self,
        client: &reqwest::Client,
        name: &str,
        max: usize,
        progress: impl Fn(u8),
    ) -> Result<Vec<u8>, UpdateError> {
        let url = format!("{}/download/{}/{name}", self.base, self.tag);
        read(client.get(url), max, progress).await
    }

    #[cfg(test)]
    pub fn for_test(tag: &str, files: &[&str]) -> Self {
        Self {
            version: version(&tag[1..]).unwrap(),
            tag: tag.into(),
            files: files.iter().map(|f| f.to_string()).collect(),
            base: RELEASES.into(),
        }
    }
}

async fn read(
    request: reqwest::RequestBuilder,
    max: usize,
    progress: impl Fn(u8),
) -> Result<Vec<u8>, UpdateError> {
    let mut response = request.send().await?.error_for_status()?;
    let length = response.content_length();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > max {
            return Err(UpdateError::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
        if let Some(length) = length.filter(|l| *l > 0) {
            progress((bytes.len() as u64 * 100 / length).min(100) as u8);
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_answer_of_github() {
        let json = r#"{"tag_name":"v0.5.10","prerelease":false,"assets":[{"name":"a","size":1}]}"#;
        let r = Release::from_answer(serde_json::from_str(json).unwrap(), RELEASES).unwrap();
        assert_eq!(r, Release::for_test("v0.5.10", &["a"]));
        assert!(r.newer_than("0.5.9").unwrap(), "compared as numbers");
        assert!(!r.newer_than("0.5.10").unwrap());
        assert!(!r.newer_than("0.6.0").unwrap(), "never goes back");
        assert!(r.newer_than("0.5.10-beta").unwrap());
        assert!(r.page().ends_with("/releases/tag/v0.5.10"));
        let bad = r#"{"tag_name":"../../other"}"#;
        assert!(Release::from_answer(serde_json::from_str(bad).unwrap(), RELEASES).is_err());
    }

    #[test]
    fn needs_the_signature_to_be_installable() {
        let mut r = Release::for_test("v1.2.3", &[]);
        r.files = vec![r.package_name(), r.manifest_name()];
        assert!(!r.installable());
        r.files.push("Duckify-v1.2.3-update.txt.sig".into());
        assert!(r.installable());
    }
}
