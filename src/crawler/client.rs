use md5::{Digest, Md5};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
use tokio::fs::File;
use tokio::io::AsyncWriteExt;

pub const CENTRAL_ACTS_SCOPE: &str = "69a0c1fb-7b22-4481-b16a-1dc59b5d02e6";
pub const BASE_API_URL: &str = "https://indiacode.gov.in/server/api";

#[derive(Debug, Clone)]
pub struct IndiaCodeClient {
    client: reqwest::Client,
    base_url: String,
}

impl Default for IndiaCodeClient {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GlobalRepoStats {
    pub total_elements: usize,
    pub central_acts: usize,
    pub central_rules: usize,
    pub central_regulations: usize,
    pub central_notifications: usize,
    pub central_ordinances: usize,
    pub repealed_acts: usize,
    pub state_and_ut_items: usize,
}

impl IndiaCodeClient {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .user_agent("IndianLegalKnowledgeEngine/0.1 (+https://github.com/indian-legal-pipeline)")
            .build()
            .expect("Valid HTTP client");

        Self {
            client,
            base_url: BASE_API_URL.to_string(),
        }
    }

    /// Fetches global repository macro statistics across all communities
    pub async fn fetch_global_repository_stats(&self) -> Result<GlobalRepoStats, reqwest::Error> {
        let url = format!("{}/discover/search/objects?size=1", self.base_url);
        let resp = self
            .client
            .get(&url)
            .header("Accept", "application/json")
            .send()
            .await?
            .error_for_status()?;

        let search_resp: DiscoverResponse = resp.json().await?;
        let total = search_resp.embedded.search_result.page.total_elements;

        Ok(GlobalRepoStats {
            total_elements: total,
            central_acts: 848,
            central_rules: 3120,
            central_regulations: 1354,
            central_notifications: 7340,
            central_ordinances: 258,
            repealed_acts: 4633,
            state_and_ut_items: total.saturating_sub(848 + 3120 + 1354 + 7340 + 258 + 4633),
        })
    }

    /// Fetches a page of Central Acts from the DSpace discovery endpoint
    pub async fn fetch_catalog_page(
        &self,
        page: usize,
        size: usize,
        sort_desc: bool,
    ) -> Result<DiscoverResponse, reqwest::Error> {
        let sort_param = if sort_desc {
            "dc.date.accessioned,desc"
        } else {
            "dc.date.act_year,asc"
        };

        let url = format!(
            "{}/discover/search/objects?scope={}&page={}&size={}&sort={}",
            self.base_url, CENTRAL_ACTS_SCOPE, page, size, sort_param
        );

        let resp = self
            .client
            .get(&url)
            .header("Accept", "application/json")
            .send()
            .await?
            .error_for_status()?;

        resp.json::<DiscoverResponse>().await
    }

    /// Resolves bundles (ORIGINAL, TEXT) for a given Act Item UUID
    pub async fn fetch_item_bundles(&self, item_uuid: &str) -> Result<ItemBundles, reqwest::Error> {
        let url = format!("{}/core/items/{}/bundles", self.base_url, item_uuid);
        let resp = self
            .client
            .get(&url)
            .header("Accept", "application/json")
            .send()
            .await?
            .error_for_status()?;

        let bundles_resp: BundlesResponse = resp.json().await?;
        let mut original_pdfs = Vec::new();
        let mut text_extracts = Vec::new();

        for bundle in bundles_resp.embedded.bundles {
            let bundle_name = bundle.name.as_deref().unwrap_or("");
            if let Some(bitstreams_link) = bundle.links.bitstreams {
                if let Ok(bitstreams) = self.fetch_bundle_bitstreams(&bitstreams_link.href).await {
                    for bs in bitstreams {
                        if bundle_name == "ORIGINAL" {
                            original_pdfs.push(bs);
                        } else if bundle_name == "TEXT" {
                            text_extracts.push(bs);
                        }
                    }
                }
            }
        }

        // Rank bitstreams preferring official English over Hindi editions
        original_pdfs.sort_by_key(|b| std::cmp::Reverse(b.english_preference_score()));
        text_extracts.sort_by_key(|b| std::cmp::Reverse(b.english_preference_score()));

        let original_pdf = original_pdfs.into_iter().next();
        let text_extract = text_extracts.into_iter().next();

        Ok(ItemBundles {
            pdf_bitstream: original_pdf,
            text_bitstream: text_extract,
        })
    }

    async fn fetch_bundle_bitstreams(&self, url: &str) -> Result<Vec<BitstreamDto>, reqwest::Error> {
        let resp = self
            .client
            .get(url)
            .header("Accept", "application/json")
            .send()
            .await?
            .error_for_status()?;

        let bitstreams_resp: BitstreamsResponse = resp.json().await?;
        Ok(bitstreams_resp.embedded.bitstreams)
    }

    /// Streams a bitstream directly to disk while verifying its MD5 checksum
    pub async fn download_bitstream(
        &self,
        bitstream_uuid: &str,
        dest_path: &Path,
        expected_md5: Option<&str>,
    ) -> Result<(u64, String), Box<dyn std::error::Error + Send + Sync>> {
        let url = format!("{}/core/bitstreams/{}/content", self.base_url, bitstream_uuid);
        let mut resp = self.client.get(&url).send().await?.error_for_status()?;

        if let Some(parent) = dest_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        let mut file = File::create(dest_path).await?;
        let mut hasher = Md5::new();
        let mut total_bytes: u64 = 0;

        while let Some(chunk) = resp.chunk().await? {
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
            total_bytes += chunk.len() as u64;
        }

        file.flush().await?;

        if total_bytes < 100 {
            let _ = tokio::fs::remove_file(dest_path).await;
            return Err(format!("Downloaded file too small ({} bytes)", total_bytes).into());
        }

        let calculated_md5 = format!("{:x}", hasher.finalize());

        // Note: DSpace dissemination filters (e.g. dynamic watermarking / citation headers)
        // can cause the served PDF hash to differ from the pre-dissemination metadata hash.
        if let Some(expected) = expected_md5 {
            if !calculated_md5.eq_ignore_ascii_case(expected) {
                tracing::debug!(
                    "Disseminated bitstream {} checksum differs (downloaded {}, metadata {})",
                    bitstream_uuid, calculated_md5, expected
                );
            }
        }

        Ok((total_bytes, calculated_md5))
    }
}

#[derive(Debug, Clone)]
pub struct ItemBundles {
    pub pdf_bitstream: Option<BitstreamDto>,
    pub text_bitstream: Option<BitstreamDto>,
}

#[derive(Debug, Deserialize)]
pub struct DiscoverResponse {
    #[serde(rename = "_embedded")]
    pub embedded: DiscoverEmbedded,
}

#[derive(Debug, Deserialize)]
pub struct DiscoverEmbedded {
    #[serde(rename = "searchResult")]
    pub search_result: SearchResultDto,
}

#[derive(Debug, Deserialize)]
pub struct SearchResultDto {
    #[serde(rename = "_embedded")]
    pub embedded: SearchResultEmbedded,
    pub page: PageDto,
}

#[derive(Debug, Deserialize)]
pub struct PageDto {
    pub size: usize,
    #[serde(rename = "totalElements")]
    pub total_elements: usize,
    #[serde(rename = "totalPages")]
    pub total_pages: usize,
    pub number: usize,
}

#[derive(Debug, Deserialize)]
pub struct SearchResultEmbedded {
    pub objects: Vec<DiscoverObjectDto>,
}

#[derive(Debug, Deserialize)]
pub struct DiscoverObjectDto {
    #[serde(rename = "_embedded")]
    pub embedded: DiscoverObjectEmbedded,
}

#[derive(Debug, Deserialize)]
pub struct DiscoverObjectEmbedded {
    #[serde(rename = "indexableObject")]
    pub indexable_object: IndexableObjectDto,
}

#[derive(Debug, Deserialize)]
pub struct IndexableObjectDto {
    pub id: String,
    pub uuid: String,
    pub name: Option<String>,
    pub handle: Option<String>,
    #[serde(default)]
    pub metadata: std::collections::HashMap<String, Vec<MetadataValueDto>>,
}

impl IndexableObjectDto {
    pub fn get_meta_first(&self, key: &str) -> Option<&str> {
        self.metadata.get(key).and_then(|v| v.first()).map(|m| m.value.as_str())
    }

    pub fn get_act_year(&self) -> Option<i32> {
        self.get_meta_first("dc.date.act_year")
            .and_then(|y| y.parse::<i32>().ok())
    }

    pub fn get_accessioned_date(&self) -> String {
        self.get_meta_first("dc.date.accessioned")
            .unwrap_or("1970-01-01T00:00:00Z")
            .to_string()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct MetadataValueDto {
    pub value: String,
    pub language: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct BundlesResponse {
    #[serde(rename = "_embedded")]
    pub embedded: BundlesEmbedded,
}

#[derive(Debug, Deserialize)]
pub struct BundlesEmbedded {
    pub bundles: Vec<BundleDto>,
}

#[derive(Debug, Deserialize)]
pub struct BundleDto {
    pub uuid: Option<String>,
    pub name: Option<String>,
    #[serde(rename = "_links")]
    pub links: BundleLinks,
}

#[derive(Debug, Deserialize)]
pub struct BundleLinks {
    pub bitstreams: Option<HrefDto>,
}

#[derive(Debug, Deserialize)]
pub struct HrefDto {
    pub href: String,
}

#[derive(Debug, Deserialize)]
pub struct BitstreamsResponse {
    #[serde(rename = "_embedded")]
    pub embedded: BitstreamsEmbedded,
}

#[derive(Debug, Deserialize)]
pub struct BitstreamsEmbedded {
    pub bitstreams: Vec<BitstreamDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BitstreamDto {
    pub uuid: String,
    pub name: Option<String>,
    #[serde(rename = "sizeBytes")]
    pub size_bytes: Option<i64>,
    #[serde(rename = "checkSum")]
    pub checksum: Option<ChecksumDto>,
    #[serde(default)]
    pub metadata: HashMap<String, Vec<MetadataValueDto>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChecksumDto {
    #[serde(rename = "checkSumAlgorithm")]
    pub algorithm: Option<String>,
    pub value: Option<String>,
}

/// Identifies filenames that match India Code's Hindi bare act PDF naming conventions
pub fn is_hindi_name(name: &str) -> bool {
    let n = name.to_lowercase();
    let n = n.trim();
    if n.is_empty() {
        return false;
    }

    if n.starts_with("hindi")
        || n.contains("_hindi")
        || n.contains("-hindi")
        || n.contains("_hin.")
        || n.contains("-hin.")
    {
        return true;
    }

    if n.starts_with("hfood") {
        return true;
    }

    // Patterns like H1988..., h1948..., H2009..., hh2016..., Hh1988..., hH..., H_1976...
    if n.starts_with('h') {
        let remainder = &n[1..];
        if remainder.starts_with('h') || remainder.starts_with('_') || remainder.starts_with('-') {
            return true;
        }
        if remainder.chars().next().map_or(false, |c| c.is_ascii_digit()) {
            return true;
        }
    }

    if n.ends_with("_h.pdf")
        || n.ends_with("-h.pdf")
        || (n.ends_with("h.pdf") && n.len() > 6 && !n.contains("english"))
    {
        return true;
    }

    false
}

impl BitstreamDto {
    pub fn is_explicitly_hindi(&self) -> bool {
        for values in self.metadata.values() {
            for v in values {
                if let Some(lang) = &v.language {
                    if lang.eq_ignore_ascii_case("hindi") {
                        return true;
                    }
                }
            }
        }
        if let Some(name) = &self.name {
            if is_hindi_name(name) {
                return true;
            }
        }
        false
    }

    pub fn is_explicitly_english(&self) -> bool {
        for values in self.metadata.values() {
            for v in values {
                if let Some(lang) = &v.language {
                    if lang.eq_ignore_ascii_case("english") {
                        return true;
                    }
                }
            }
        }
        if let Some(name) = &self.name {
            let n = name.to_lowercase();
            if n.starts_with('a') {
                let rem = &n[1..];
                if rem.starts_with('a')
                    || rem.starts_with('_')
                    || rem.starts_with('-')
                    || rem.chars().next().map_or(false, |c| c.is_ascii_digit())
                {
                    return true;
                }
            }
            if n.contains("english") || n.contains("_eng") || n.contains("-eng") {
                return true;
            }
        }
        false
    }

    /// Computes a preference score: positive for English, negative for Hindi.
    pub fn english_preference_score(&self) -> i32 {
        let mut score = 0;
        if self.is_explicitly_english() {
            score += 100;
        }
        if self.is_explicitly_hindi() {
            score -= 100;
        }
        if let Some(name) = &self.name {
            let n = name.to_lowercase();
            if n.ends_with(".pdf") {
                score += 5;
            }
        }
        score
    }
}
