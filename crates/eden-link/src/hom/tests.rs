//! The hom GET over a transport double, and the real transport's refusal
//! without a permit. Nothing here dials: the only hosts are `.invalid`.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use std::sync::Mutex;

use eden_core::Scheme;
use eden_network::http::{HttpResponse, default_transport};

use super::*;

/// A `.invalid` origin (RFC 6761): never resolves.
const HOST: &str = "hom.invalid";
/// A path as `eden_client::qol::web::hom_character_path` writes one.
const PATH: &str = "/character/Ann%20Example";

/// What the double saw of each request.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    method: HttpMethod,
    scheme: Scheme,
    host: String,
    path: String,
    query: bool,
    headers: usize,
    cap: usize,
    budget: Duration,
}

/// Answers every request with `answer` and records it.
#[derive(Debug)]
struct Double {
    answer: Result<HttpResponse, HomFetchError>,
    seen: Mutex<Vec<Seen>>,
}

impl HttpTransport for Double {
    fn execute(&self, req: &HttpRequest<'_>) -> Result<HttpResponse, HomFetchError> {
        self.seen.lock().unwrap().push(Seen {
            method: req.method,
            scheme: req.origin.scheme(),
            host: req.origin.host().to_owned(),
            path: req.path.to_owned(),
            query: req.query.is_some(),
            headers: req.headers.len(),
            cap: req.max_response_bytes,
            budget: req.budget,
        });
        self.answer.clone()
    }
}

fn fetcher(answer: Result<HttpResponse, HomFetchError>) -> (Arc<Double>, HomFetcher) {
    let double = Arc::new(Double {
        answer,
        seen: Mutex::new(Vec::new()),
    });
    let transport: Arc<dyn HttpTransport> = double.clone();
    (
        double,
        HomFetcher::with_transport(transport, Origin::secure(HOST)),
    )
}

/// One GET of the character's path, GWToolbox's timeout, Eden's cap.
#[test]
fn one_get_of_the_characters_path_with_gwtoolboxs_timeout_and_a_cap() {
    let body = br#"{"legacy_bits":"abc"}"#.to_vec();
    let (double, hom) = fetcher(Ok(HttpResponse {
        status: 200,
        body: body.clone(),
    }));
    assert_eq!(hom.fetch(PATH), Ok(body));
    let seen = double.seen.lock().unwrap().clone();
    assert_eq!(
        seen,
        [Seen {
            method: HttpMethod::Get,
            scheme: Scheme::Https,
            host: HOST.to_owned(),
            path: PATH.to_owned(),
            query: false,
            headers: 0,
            cap: MAX_HOM_BYTES,
            budget: Duration::from_secs(10),
        }]
    );
}

/// A non-2xx (a redirect too) or the transport's error is a failure.
#[test]
fn a_non_2xx_answer_or_a_transport_error_is_a_failure() {
    for status in [199, 302, 404, 503] {
        let (_, hom) = fetcher(Ok(HttpResponse {
            status,
            body: b"{}".to_vec(),
        }));
        assert_eq!(hom.fetch(PATH), Err(HomFetchError::Status(status)));
    }
    let (_, hom) = fetcher(Err(HomFetchError::BodyTooLarge {
        limit: MAX_HOM_BYTES,
    }));
    assert!(matches!(
        hom.fetch(PATH),
        Err(HomFetchError::BodyTooLarge { .. })
    ));
}

/// The real transport without the user's permit refuses the host before
/// any lookup, so nothing leaves the process.
#[test]
fn without_a_permit_the_real_transport_refuses_before_any_lookup() {
    let hom = HomFetcher::with_transport(default_transport(0), Origin::secure(HOST));
    assert_eq!(hom.fetch(PATH), Err(HomFetchError::DialRefused));
}
