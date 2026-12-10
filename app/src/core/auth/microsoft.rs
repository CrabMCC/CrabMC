use crate::error::{LauncherError, Result};
use qrcode::{Color, QrCode};
use reqwest::Client;
use serde::Deserialize;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const DEVICE_CODE_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
pub(super) const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const OAUTH_SCOPE: &str = "XboxLive.signin offline_access";

/// Identificador público padrão do CrabMC registrado na Microsoft.
pub const CLIENT_ID: &str = "92b367cc-fd0d-48f6-b2dd-631383a2cda5";

/// Retorna o Microsoft OAuth Public Client ID efetivo, priorizando o valor personalizado
/// configurado em Settings → Services quando presente e usando o padrão do launcher caso contrário.
/// Nunca é tratado como API Key ou Client Secret.
pub fn effective_client_id() -> String {
    crate::core::service_credentials::custom_microsoft_client_id()
        .unwrap_or_else(|| CLIENT_ID.to_string())
}

/// Gera a matriz booleana de um QR Code localmente (sem serviços externos).
/// Retorna `(largura, módulos)` onde `true` representa módulo escuro.
pub fn generate_qr_matrix(content: &str) -> Result<(usize, Vec<bool>)> {
    let code = QrCode::new(content.as_bytes())
        .map_err(|err| LauncherError::Auth(format!("Failed to generate QR code: {err}")))?;
    let width = code.width();
    let modules: Vec<bool> = code
        .into_colors()
        .into_iter()
        .map(|c| c == Color::Dark)
        .collect();
    Ok((width, modules))
}

/// Resposta inicial do fluxo OAuth 2.0 Device Code da Microsoft.
#[derive(Clone, Deserialize)]
pub struct DeviceCodeResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    #[serde(default)]
    pub verification_uri_complete: Option<String>,
    pub expires_in: u64,
    #[serde(default = "default_interval")]
    pub interval: u64,
    #[serde(default)]
    pub message: String,
}

impl DeviceCodeResponse {
    /// URL preferencial para QR Code e abertura no navegador.
    pub fn qr_target_url(&self) -> &str {
        self.verification_uri_complete
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.verification_uri)
    }
}

fn default_interval() -> u64 {
    5
}

/// Tokens retornados pelo endpoint OAuth 2.0 da Microsoft.
#[derive(Deserialize)]
pub struct MicrosoftTokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    pub expires_in: u64,
}

#[derive(Debug, Deserialize)]
struct TokenErrorResponse {
    error: String,
}

pub(super) async fn send(
    request: reqwest::RequestBuilder,
    stage: &str,
) -> Result<reqwest::Response> {
    request.send().await.map_err(|_| {
        LauncherError::Auth(format!(
            "{stage}: network request failed. Please try again."
        ))
    })
}

pub(super) async fn decode<T: serde::de::DeserializeOwned>(
    response: reqwest::Response,
    stage: &str,
) -> Result<T> {
    response
        .json()
        .await
        .map_err(|_| LauncherError::Auth(format!("{stage}: invalid response from the service.")))
}
/// Inicia o fluxo OAuth 2.0 Device Code com o Client ID da distribuição.
pub async fn start_device_code_flow(
    client: &Client,
    client_id: &str,
) -> Result<DeviceCodeResponse> {
    start_device_at(client, client_id, DEVICE_CODE_URL).await
}

async fn start_device_at(
    client: &Client,
    client_id: &str,
    endpoint: &str,
) -> Result<DeviceCodeResponse> {
    let resp = send(
        client
            .post(endpoint)
            .form(&[("client_id", client_id), ("scope", OAUTH_SCOPE)]),
        "Request sign-in code",
    )
    .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let error = resp.json::<TokenErrorResponse>().await.ok();
        if error.is_some_and(|body| {
            matches!(
                body.error.as_str(),
                "invalid_client" | "unauthorized_client" | "invalid_scope"
            )
        }) {
            return Err(LauncherError::Auth(
                "Microsoft rejected CrabMC's public-client or scope configuration.".into(),
            ));
        }
        return Err(LauncherError::Auth(format!(
            "Could not start Microsoft sign-in (HTTP {status}). Please try again later."
        )));
    }

    let device: DeviceCodeResponse = decode(resp, "Request sign-in code").await?;
    let url = reqwest::Url::parse(device.qr_target_url()).ok();
    if !url.is_some_and(|url| {
        url.scheme() == "https"
            && matches!(
                url.host_str(),
                Some(
                    "microsoft.com"
                        | "www.microsoft.com"
                        | "login.microsoftonline.com"
                        | "login.live.com"
                )
            )
            && url.username().is_empty()
            && url.password().is_none()
    }) || device.user_code.is_empty()
        || device.device_code.is_empty()
    {
        return Err(LauncherError::Auth(
            "Microsoft returned an invalid sign-in code or URL.".into(),
        ));
    }
    Ok(device)
}

/// Aguarda a conclusão do login no navegador pelo usuário (Device Code polling).
pub async fn poll_device_code_token(
    client: &Client,
    client_id: &str,
    device: &DeviceCodeResponse,
    cancel: &CancellationToken,
) -> Result<MicrosoftTokenResponse> {
    poll_device_at(client, client_id, device, cancel, TOKEN_URL).await
}

async fn poll_device_at(
    client: &Client,
    client_id: &str,
    device: &DeviceCodeResponse,
    cancel: &CancellationToken,
    endpoint: &str,
) -> Result<MicrosoftTokenResponse> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(LauncherError::Cancelled),
        _ = tokio::time::sleep(Duration::from_secs(device.expires_in.min(3600))) =>
            Err(LauncherError::Auth("Sign-in code expired. Please try again.".into())),
        result = poll_token(client, client_id, device, endpoint) => result,
    }
}

async fn poll_token(
    client: &Client,
    client_id: &str,
    device: &DeviceCodeResponse,
    token_url: &str,
) -> Result<MicrosoftTokenResponse> {
    let mut interval_secs = device.interval.clamp(1, 3600);
    loop {
        tokio::time::sleep(Duration::from_secs(interval_secs)).await;
        let response = client
            .post(token_url)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", client_id),
                ("device_code", &device.device_code),
            ])
            .send()
            .await;
        let resp = match response {
            Ok(response) => response,
            Err(error) if error.is_timeout() => {
                interval_secs *= 2;
                continue;
            }
            Err(_) => {
                return Err(LauncherError::Auth(
                    "Microsoft sign-in: network request failed.".into(),
                ));
            }
        };

        if resp.status().is_success() {
            return decode(resp, "Microsoft sign-in").await;
        }

        let err_body = resp.json::<TokenErrorResponse>().await.ok();
        match err_body.as_ref().map(|e| e.error.as_str()) {
            Some("authorization_pending") => continue,
            Some("slow_down") => {
                interval_secs += 5;
                continue;
            }
            Some("authorization_declined" | "access_denied") => {
                return Err(LauncherError::Auth(
                    "Microsoft sign-in was declined.".to_string(),
                ));
            }
            Some("expired_token") => {
                return Err(LauncherError::Auth(
                    "Sign-in code expired. Please try again.".to_string(),
                ));
            }
            Some("bad_verification_code") => {
                return Err(LauncherError::Auth(
                    "Microsoft rejected the sign-in code. Request a new one and try again.".into(),
                ));
            }
            _ => {
                return Err(LauncherError::Auth(
                    "Microsoft could not verify the sign-in code. Please try again.".into(),
                ));
            }
        }
    }
}

/// Renova o access token Microsoft usando um refresh token previamente salvo.
pub async fn refresh_microsoft_token(
    client: &Client,
    client_id: &str,
    refresh_token: &str,
) -> Result<MicrosoftTokenResponse> {
    refresh_at(client, client_id, refresh_token, TOKEN_URL).await
}

pub(super) async fn refresh_at(
    client: &Client,
    client_id: &str,
    refresh_token: &str,
    endpoint: &str,
) -> Result<MicrosoftTokenResponse> {
    let resp = send(
        client.post(endpoint).form(&[
            ("grant_type", "refresh_token"),
            ("client_id", client_id),
            ("refresh_token", refresh_token),
            ("scope", OAUTH_SCOPE),
        ]),
        "Microsoft session refresh",
    )
    .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        if resp.json::<TokenErrorResponse>().await.is_ok_and(|body| {
            matches!(
                body.error.as_str(),
                "invalid_grant" | "interaction_required" | "login_required" | "consent_required"
            )
        }) {
            return Err(LauncherError::AuthSignInRequired);
        }
        return Err(LauncherError::Auth(format!(
            "Microsoft session refresh failed (HTTP {status}). Please try again."
        )));
    }

    decode(resp, "Microsoft session refresh").await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::auth::test_http::{Reply, serve};

    #[tokio::test]
    async fn device_flow_polls_until_authorized_and_handles_revocation() {
        let (base, server) = serve(vec![
            Reply {
                path: "/devicecode",
                request_contains: "scope=XboxLive.signin+offline_access",
                status: 200,
                json: r#"{"device_code":"example","user_code":"ABCD","verification_uri":"https://www.microsoft.com/link","expires_in":60,"interval":1}"#,
            },
            Reply {
                path: "/token",
                request_contains: "device_code=example",
                status: 400,
                json: r#"{"error":"authorization_pending"}"#,
            },
            Reply {
                path: "/token",
                request_contains: "device_code=example",
                status: 200,
                json: r#"{"access_token":"test-access","refresh_token":"test-refresh","expires_in":3600}"#,
            },
            Reply {
                path: "/token",
                request_contains: "refresh_token=test-refresh",
                status: 400,
                json: r#"{"error":"invalid_grant","error_description":"secret-from-server"}"#,
            },
        ]);
        let client = Client::builder().no_proxy().build().unwrap();
        let device = start_device_at(
            &client,
            CLIENT_ID,
            base.join("devicecode").unwrap().as_str(),
        )
        .await
        .unwrap();
        assert_eq!(device.user_code, "ABCD");
        assert!(generate_qr_matrix(device.qr_target_url()).is_ok());
        let token_url = base.join("token").unwrap();
        let result = poll_device_at(
            &client,
            CLIENT_ID,
            &device,
            &CancellationToken::new(),
            token_url.as_str(),
        )
        .await
        .unwrap();
        assert_eq!(result.access_token, "test-access");
        let refresh = result.refresh_token.unwrap();
        assert!(matches!(
            refresh_at(&client, CLIENT_ID, &refresh, token_url.as_str()).await,
            Err(LauncherError::AuthSignInRequired)
        ));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn polling_expires_and_cancels_before_contacting_the_server() {
        let client = Client::new();
        let mut device = DeviceCodeResponse {
            device_code: "test".into(),
            user_code: "ABCD".into(),
            verification_uri: "https://www.microsoft.com/link".into(),
            verification_uri_complete: None,
            expires_in: 0,
            interval: 60,
            message: String::new(),
        };
        let cancel = CancellationToken::new();
        let result = poll_device_code_token(&client, CLIENT_ID, &device, &cancel).await;
        assert!(matches!(result, Err(LauncherError::Auth(message)) if message.contains("expired")));
        device.expires_in = 60;
        let (result, ()) = tokio::join!(
            poll_device_code_token(&client, CLIENT_ID, &device, &cancel),
            async {
                tokio::task::yield_now().await;
                cancel.cancel();
            },
        );
        assert!(matches!(result, Err(LauncherError::Cancelled)));
    }
}
