use std::{convert::Infallible, time::Duration};

use axum::{
    body::{Body, Bytes, to_bytes},
    extract::ConnectInfo,
    http::{HeaderMap, StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use tokio::sync::{mpsc, oneshot};

const BODY_LIMIT: usize = 8 * 1024 * 1024;
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);

struct ReadBody(tokio::task::JoinHandle<()>);

impl Drop for ReadBody {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(crate) struct Request {
    pub(crate) resource: String,
    pub(crate) path: String,
    pub(crate) address: String,
    pub(crate) method: String,
    pub(crate) headers: HeaderMap,
    pub(crate) body: oneshot::Receiver<Option<Bytes>>,
    pub(crate) head: oneshot::Sender<Option<(StatusCode, HeaderMap)>>,
    pub(crate) chunks: mpsc::UnboundedSender<Bytes>,
}

pub(super) async fn handle(parts: &Parts, body: Body) -> Option<Response> {
    let sender = parts.extensions.get::<mpsc::Sender<Request>>()?;
    let (resource, _) = parts.uri.path().strip_prefix('/')?.split_once('/')?;
    if resource.is_empty() {
        return None;
    }
    let address = parts
        .extensions
        .get::<ConnectInfo<std::net::SocketAddr>>()
        .map_or_else(String::new, |ConnectInfo(peer)| peer.to_string());
    let target = parts.uri.path_and_query()?.as_str();
    let (body_sender, input) = oneshot::channel();
    let (head, output) = oneshot::channel();
    let (chunks, stream) = mpsc::unbounded_channel();
    let request = Request {
        resource: resource.to_owned(),
        path: target[resource.len() + 1..].to_owned(),
        address,
        method: parts.method.as_str().to_owned(),
        headers: parts.headers.clone(),
        body: input,
        head,
        chunks,
    };
    if sender.try_send(request).is_err() {
        return Some(StatusCode::SERVICE_UNAVAILABLE.into_response());
    }
    let reader = ReadBody(tokio::spawn(async move {
        let body = to_bytes(body, BODY_LIMIT);
        let result = tokio::time::timeout(RESPONSE_TIMEOUT, body).await;
        let _ = body_sender.send(result.ok().and_then(Result::ok));
    }));
    match tokio::time::timeout(RESPONSE_TIMEOUT, output).await {
        Ok(Ok(Some((status, headers)))) => {
            let body =
                futures_util::stream::unfold((stream, reader), |(mut stream, reader)| async {
                    stream
                        .recv()
                        .await
                        .map(|chunk| (Ok::<_, Infallible>(chunk), (stream, reader)))
                });
            let mut response = (status, Body::from_stream(body)).into_response();
            *response.headers_mut() = headers;
            Some(response)
        }
        Ok(Ok(None)) => None,
        Ok(Err(_)) => Some(StatusCode::SERVICE_UNAVAILABLE.into_response()),
        Err(_) => Some(StatusCode::GATEWAY_TIMEOUT.into_response()),
    }
}
