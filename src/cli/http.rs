// CLI HTTP 客户端：统一 base URL、错误体解析与退出码映射。
use super::error::{CliError, CliResult};
use reqwest::StatusCode;
use serde_json::Value;
use std::time::Duration;

#[derive(Clone)]
pub struct ApiClient {
    base: String,
    http: reqwest::Client,
}

impl ApiClient {
    pub fn new(base: impl Into<String>) -> CliResult<Self> {
        let base = base.into().trim_end_matches('/').to_string();
        if base.is_empty() {
            return Err(CliError::usage("base URL 为空"));
        }
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|e| CliError::general(format!("创建 HTTP 客户端失败: {}", e)))?;
        Ok(Self { base, http })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub async fn get(&self, path: &str) -> CliResult<Value> {
        let resp = self
            .http
            .get(self.url(path))
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(conn_err)?;
        self.handle(resp).await
    }

    /// GET + query 参数；空值不拼接。错误信息包含 path 与状态码。
    pub async fn get_query(&self, path: &str, params: &[(&str, String)]) -> CliResult<Value> {
        let mut url = reqwest::Url::parse(&self.url(path))
            .map_err(|e| CliError::general(format!("URL 非法 {}: {}", path, e)))?;
        {
            let mut pairs = url.query_pairs_mut();
            for (k, v) in params {
                if !v.trim().is_empty() {
                    pairs.append_pair(k, v);
                }
            }
        }
        let resp = self
            .http
            .get(url)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(conn_err)?;
        let status = resp.status();
        self.handle(resp).await.map_err(|mut e| {
            e.message = format!("{} (path={}, status={})", e.message, path, status.as_u16());
            e
        })
    }

    pub async fn post(&self, path: &str, body: Value) -> CliResult<Value> {
        let resp = self
            .http
            .post(self.url(path))
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&body)
            .send()
            .await
            .map_err(conn_err)?;
        self.handle(resp).await
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, if path.starts_with('/') { path.to_string() } else { format!("/{}", path) })
    }

    async fn handle(&self, resp: reqwest::Response) -> CliResult<Value> {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(body);
        }
        let message = body["error"]["message"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                if text.trim().is_empty() { format!("HTTP {}", status.as_u16()) } else { text.chars().take(300).collect() }
            });
        let kind = body["error"]["code"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("HTTP_ERROR");
        let code = match status {
            StatusCode::NOT_FOUND => 7,
            StatusCode::CONFLICT | StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => 8,
            _ => 1,
        };
        Err(CliError::new(code, kind, message))
    }
}

fn conn_err(e: reqwest::Error) -> CliError {
    if e.is_connect() {
        CliError::no_daemon(format!("无法连接 ai-automation 实例: {}", e))
    } else if e.is_timeout() {
        CliError::general(format!("请求超时: {}", e))
    } else {
        CliError::general(format!("请求失败: {}", e))
    }
}
