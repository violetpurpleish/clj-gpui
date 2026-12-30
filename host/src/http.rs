use anyhow::Result;
use futures::{AsyncReadExt as _, future::BoxFuture};
use gpui_kit::http_client::{
    AsyncBody, HttpClient, RedirectPolicy, RequestTimeout, Response, Url, http,
};
use std::time::Duration;

/// Lightweight reqwest-backed `HttpClient` for loading remote images (`Avatar`
/// `:src`, `img` URIs, etc.) against GPUI's `gpui_http_client` trait.
pub struct HostHttpClient {
    user_agent: http::HeaderValue,
    default_client: reqwest::blocking::Client,
}

impl HostHttpClient {
    pub fn user_agent(agent: &str) -> Result<Self> {
        let user_agent = http::HeaderValue::from_str(agent)?;
        let default_client =
            Self::client_builder(agent, reqwest::redirect::Policy::none())?.build()?;
        Ok(Self {
            user_agent,
            default_client,
        })
    }

    fn client_builder(
        agent: &str,
        redirect: reqwest::redirect::Policy,
    ) -> Result<reqwest::blocking::ClientBuilder> {
        Ok(reqwest::blocking::Client::builder()
            .user_agent(agent)
            .connect_timeout(Duration::from_secs(10))
            .redirect(redirect))
    }
}

impl HttpClient for HostHttpClient {
    fn user_agent(&self) -> Option<&http::HeaderValue> {
        Some(&self.user_agent)
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(
        &self,
        req: http::Request<AsyncBody>,
    ) -> BoxFuture<'static, Result<Response<AsyncBody>>> {
        let default_client = self.default_client.clone();
        let user_agent = self
            .user_agent
            .to_str()
            .unwrap_or("clj-gpui/host")
            .to_string();

        Box::pin(async move {
            let (parts, mut body) = req.into_parts();
            let mut body_bytes = Vec::new();
            body.read_to_end(&mut body_bytes).await?;

            let redirect = parts
                .extensions
                .get::<RedirectPolicy>()
                .cloned()
                .unwrap_or_default();
            let timeout = parts.extensions.get::<RequestTimeout>().map(|t| t.0);

            let (tx, rx) = async_channel::bounded(1);
            std::thread::spawn(move || {
                let result = (|| -> Result<Response<AsyncBody>> {
                    let client = match redirect {
                        RedirectPolicy::NoFollow => default_client,
                        RedirectPolicy::FollowLimit(limit) => Self::client_builder(
                            &user_agent,
                            reqwest::redirect::Policy::limited(limit as usize),
                        )?
                        .build()?,
                        RedirectPolicy::FollowAll => Self::client_builder(
                            &user_agent,
                            reqwest::redirect::Policy::limited(10),
                        )?
                        .build()?,
                    };

                    let method = reqwest::Method::from_bytes(parts.method.as_str().as_bytes())?;
                    let mut builder = client.request(method, parts.uri.to_string());
                    for (name, value) in &parts.headers {
                        builder = builder.header(name.as_str(), value.as_bytes());
                    }
                    if let Some(timeout) = timeout {
                        builder = builder.timeout(timeout);
                    }
                    if !body_bytes.is_empty() {
                        builder = builder.body(body_bytes);
                    }

                    let resp = builder.send()?;
                    let status = http::StatusCode::from_u16(resp.status().as_u16())?;
                    let mut response = Response::builder().status(status);
                    for (name, value) in resp.headers() {
                        if let (Ok(name), Ok(value)) = (
                            http::header::HeaderName::from_bytes(name.as_str().as_bytes()),
                            http::header::HeaderValue::from_bytes(value.as_bytes()),
                        ) {
                            response = response.header(name, value);
                        }
                    }
                    let bytes = resp.bytes()?;
                    Ok(response.body(AsyncBody::from(bytes.to_vec()))?)
                })();
                let _ = tx.send_blocking(result);
            });

            rx.recv()
                .await
                .map_err(|_| anyhow::anyhow!("HTTP worker exited before replying"))?
        })
    }
}
