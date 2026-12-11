use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum NormativeType {
    Obligation,
    Prohibition,
    Permission,
    Definition,
    Procedural,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TemporalValidity {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enacted_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commenced_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repealed_date: Option<String>,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repealed_predecessor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub successor_provision: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SectionClassification {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cognizable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bailable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compoundable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub triable_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OKFSectionMetadata {
    pub r#type: String,
    pub id: String,
    pub act_id: String,
    pub act_title: String,
    pub chapter: String,
    pub section_number: String,
    pub title: String,
    pub temporal: TemporalValidity,
    pub jurisdiction: String,
    pub normative_type: NormativeType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classification: Option<SectionClassification>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cross_references: Vec<String>,
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub formal_specs: std::collections::HashMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doctrinal_names: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colloquial_queries: Vec<String>,
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub subsection_doctrines: std::collections::HashMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub last_verified: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OKFSectionDocument {
    pub metadata: OKFSectionMetadata,
    pub body_text: String,
    #[serde(default)]
    pub provisos: Vec<String>,
    #[serde(default)]
    pub explanations: Vec<String>,
    #[serde(default)]
    pub illustrations: Vec<String>,
}
