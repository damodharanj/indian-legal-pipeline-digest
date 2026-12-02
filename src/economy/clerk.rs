use axum::{
    http::{HeaderMap, StatusCode},
    Json,
};
use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine as _};
use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClerkClaims {
    pub sub: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub exp: usize,
    #[serde(default)]
    pub iat: usize,
}

#[derive(Debug, Clone, Deserialize)]
struct JwkKey {
    kid: String,
    kty: String,
    #[serde(default)]
    n: Option<String>,
    #[serde(default)]
    e: Option<String>,
}

#[derive(Debug, Deserialize)]
struct JwksResponse {
    keys: Vec<JwkKey>,
}

#[derive(Clone)]
pub struct ClerkAuthVerifier {
    publishable_key: Option<String>,
    secret_key: Option<String>,
    frontend_domain: Option<String>,
    jwks_cache: Arc<RwLock<HashMap<String, JwkKey>>>,
    http: reqwest::Client,
}

impl ClerkAuthVerifier {
    pub fn from_env() -> Self {
        let publishable_key = std::env::var("CLERK_PUBLISHABLE_KEY")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let secret_key = std::env::var("CLERK_SECRET_KEY")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let frontend_domain = publishable_key
            .as_deref()
            .and_then(Self::decode_frontend_domain);

        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap_or_default();

        Self {
            publishable_key,
            secret_key,
            frontend_domain,
            jwks_cache: Arc::new(RwLock::new(HashMap::new())),
            http,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.publishable_key.is_some() && self.secret_key.is_some()
    }

    pub fn publishable_key(&self) -> Option<&str> {
        self.publishable_key.as_deref()
    }

    pub fn frontend_domain(&self) -> Option<&str> {
        self.frontend_domain.as_deref()
    }

    pub fn decode_frontend_domain(pk: &str) -> Option<String> {
        let b64_part = pk
            .strip_prefix("pk_test_")
            .or_else(|| pk.strip_prefix("pk_live_"))?
            .trim()
            .trim_end_matches('=');
        let bytes = STANDARD_NO_PAD.decode(b64_part).ok()?;
        let decoded = String::from_utf8(bytes).ok()?;
        let clean = decoded.trim_end_matches('$').trim().to_string();
        if clean.is_empty() {
            None
        } else {
            Some(clean)
        }
    }

    async fn refresh_jwks(&self) -> Result<(), String> {
        let mut keys_map = HashMap::new();

        // Try Clerk Frontend API .well-known/jwks.json first
        if let Some(domain) = &self.frontend_domain {
            let url = format!("https://{}/.well-known/jwks.json", domain);
            if let Ok(resp) = self.http.get(&url).send().await {
                if resp.status().is_success() {
                    if let Ok(jwks) = resp.json::<JwksResponse>().await {
                        for k in jwks.keys {
                            keys_map.insert(k.kid.clone(), k);
                        }
                    }
                }
            }
        }

        // Fallback to Clerk Backend API /v1/jwks using CLERK_SECRET_KEY
        if keys_map.is_empty() {
            if let Some(sk) = &self.secret_key {
                let resp = self
                    .http
                    .get("https://api.clerk.com/v1/jwks")
                    .bearer_auth(sk)
                    .send()
                    .await
                    .map_err(|e| format!("Failed to fetch Clerk JWKS: {}", e))?;

                if !resp.status().is_success() {
                    return Err(format!("Clerk JWKS returned status {}", resp.status()));
                }
                let jwks = resp
                    .json::<JwksResponse>()
                    .await
                    .map_err(|e| format!("Invalid Clerk JWKS JSON: {}", e))?;
                for k in jwks.keys {
                    keys_map.insert(k.kid.clone(), k);
                }
            }
        }

        if keys_map.is_empty() {
            return Err("No JWKS keys available from Clerk".to_string());
        }

        let mut guard = self.jwks_cache.write().await;
        *guard = keys_map;
        Ok(())
    }

    async fn get_jwk(&self, kid: &str) -> Result<JwkKey, String> {
        {
            let guard = self.jwks_cache.read().await;
            if let Some(k) = guard.get(kid) {
                return Ok(k.clone());
            }
        }

        self.refresh_jwks().await?;

        let guard = self.jwks_cache.read().await;
        guard
            .get(kid)
            .cloned()
            .ok_or_else(|| format!("Unknown JWKS key id '{}'", kid))
    }

    pub async fn verify_token(&self, token: &str) -> Result<ClerkClaims, String> {
        let header = decode_header(token).map_err(|e| format!("Invalid JWT header: {}", e))?;
        let kid = header
            .kid
            .ok_or_else(|| "JWT missing 'kid' header".to_string())?;

        let jwk = self.get_jwk(&kid).await?;
        if jwk.kty != "RSA" {
            return Err(format!("Unsupported JWK key type '{}'", jwk.kty));
        }
        let n = jwk.n.ok_or_else(|| "JWK missing modulus 'n'".to_string())?;
        let e = jwk.e.ok_or_else(|| "JWK missing exponent 'e'".to_string())?;

        let decoding_key = DecodingKey::from_rsa_components(&n, &e)
            .map_err(|err| format!("Invalid RSA JWK components: {}", err))?;

        let mut validation = Validation::new(Algorithm::RS256);
        validation.leeway = 30;
        validation.validate_aud = false;

        let token_data = decode::<ClerkClaims>(token, &decoding_key, &validation)
            .map_err(|err| format!("Clerk JWT verification failed: {}", err))?;

        Ok(token_data.claims)
    }

    pub async fn extract_clerk_user(
        &self,
        headers: &HeaderMap,
    ) -> Result<ClerkClaims, (StatusCode, Json<Value>)> {
        let auth_header = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")));

        let token = match auth_header {
            Some(t) if !t.trim().is_empty() => t.trim(),
            _ => {
                return Err((
                    StatusCode::UNAUTHORIZED,
                    Json(json!({
                        "error": "Missing Clerk session Bearer token",
                        "code": "CLERK_AUTH_REQUIRED"
                    })),
                ));
            }
        };

        self.verify_token(token).await.map_err(|err| {
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "error": err,
                    "code": "CLERK_INVALID_TOKEN"
                })),
            )
        })
    }
}
