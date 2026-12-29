//! The line to a service: one request, and one answer or why there is none.

use std::pin::Pin;
use std::time::Duration;

use anthropic::transport::http::{Method, Request, Response, StatusCode, header};
use anthropic::transport::{AsyncSleep, AttemptOptions, Body, HttpClient, TransportError, TransportErrorKind};
use serde_json::Value;

use super::messages;
use crate::Trouble;
use crate::work::Refused;

/// How long is waited before each new try of a request that found the service busy.
const AGAIN: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(4)];

type Soon<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
type Sends =
    dyn Fn(Request<Body>, AttemptOptions) -> Soon<'static, Result<Response<Body>, TransportError>> + Send + Sync;
type Sleeps = dyn Fn(Duration) -> Soon<'static, ()> + Send + Sync;

pub struct Line {
    address: String,
    key: String,
    /// Whether the service is on the author's side: on this computer, or in a place of their own.
    near: bool,
    sends: Box<Sends>,
    sleeps: Box<Sleeps>,
}

impl Line {
    pub fn new(address: &str, key: &str, near: bool, http: impl HttpClient, sleep: impl AsyncSleep) -> Self {
        let (http, sleep) = (std::sync::Arc::new(http), std::sync::Arc::new(sleep));
        Self {
            address: address.trim_end_matches('/').to_owned(),
            key: key.to_owned(),
            near,
            sends: Box::new(move |request, options| {
                let http = http.clone();
                Box::pin(async move { http.send(request, options).await })
            }),
            sleeps: Box::new(move |time| {
                let sleep = sleep.clone();
                Box::pin(async move { sleep.sleep(time).await })
            }),
        }
    }

    pub async fn get(&self, path: &str, patience: Duration) -> Result<Value, Refused> {
        self.asks(Method::GET, path, None, patience).await
    }

    pub async fn post(&self, path: &str, body: &Value, patience: Duration) -> Result<Value, Refused> {
        self.asks(Method::POST, path, Some(body), patience).await
    }

    async fn asks(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        patience: Duration,
    ) -> Result<Value, Refused> {
        let mut waits = AGAIN.into_iter();
        loop {
            let refused = match self.once(method.clone(), path, body, patience).await {
                Ok((status, said)) if status.is_success() && said.get("error").is_none_or(Value::is_null) => {
                    return Ok(said);
                }
                Ok((status, said)) => refusal(status, &said),
                Err(refused) => refused,
            };
            match waits.next() {
                Some(wait) if refused.why == Trouble::Busy => (self.sleeps)(wait).await,
                _ => return Err(refused),
            }
        }
    }

    /// Whether the service has something at `path` that takes requests.
    pub async fn has(&self, path: &str, patience: Duration) -> Result<bool, Refused> {
        // An empty request is refused where there is something, for what it lacks.
        let empty = Value::Object(serde_json::Map::new());
        let (status, _) = self.once(Method::POST, path, Some(&empty), patience).await?;
        // LM Studio answers what it does not know with 200.
        Ok(!matches!(status.as_u16(), 200 | 404 | 405 | 501))
    }

    async fn once(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        patience: Duration,
    ) -> Result<(StatusCode, Value), Refused> {
        let mut request = Request::builder().method(method).uri(format!("{}{path}", self.address));
        if !self.key.is_empty() {
            request = request.header(header::AUTHORIZATION, format!("Bearer {}", self.key));
        }
        if path == messages::PATH {
            request = request.header("anthropic-version", messages::VERSION);
        }
        let body = match body {
            None => Body::default(),
            Some(body) => {
                request = request.header(header::CONTENT_TYPE, "application/json");
                Body::from(body.to_string())
            }
        };
        // The key or the address may hold what no request can.
        let request = request.body(body).map_err(|_| Refused::from(Trouble::Key))?;
        let mut options = AttemptOptions::default();
        options.timeout = Some(patience);
        let answer = (self.sends)(request, options).await.map_err(|error| Refused::from(self.lost(&error)))?;
        let status = answer.status();
        let bytes = answer.into_body().bytes().await.map_err(|_| Trouble::Failed)?;
        Ok((status, serde_json::from_slice(&bytes).unwrap_or_default()))
    }

    fn lost(&self, error: &TransportError) -> Trouble {
        match error.kind() {
            TransportErrorKind::Timeout => Trouble::Slow,
            _ if self.near => Trouble::Asleep,
            TransportErrorKind::ConnectTimeout => Trouble::Slow,
            _ => Trouble::Unreachable,
        }
    }
}

/// Why a service refused, by the status of its answer and what the answer says.
fn refusal(status: StatusCode, said: &Value) -> Refused {
    let error = &said["error"];
    let told = |word: &str| [&error["code"], &error["type"]].iter().any(|told| told.as_str() == Some(word));
    // Most of them have no word of their own for a request that is longer than the model holds.
    let long = || error["message"].as_str().is_some_and(|message| message.to_lowercase().contains("context"));
    let why = match status.as_u16() {
        400 if told("context_length_exceeded") || long() => Trouble::TooLong,
        _ if told("insufficient_quota") => Trouble::Credit,
        401 => Trouble::Key,
        402 => Trouble::Credit,
        403 | 404 => Trouble::Model,
        413 => Trouble::TooLong,
        408 | 504 | 524 => Trouble::Slow,
        429 | 502 | 503 | 529 => Trouble::Busy,
        _ => Trouble::Failed,
    };
    let model = matches!(status.as_u16(), 400 | 403 | 404 | 422) && why != Trouble::TooLong;
    Refused { why, model }
}
