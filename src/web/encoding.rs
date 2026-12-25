//! event streams compressed as they go: every frame leaves the encoder
//! whole, so a browser reads it the moment it is written

use std::io::Write;

use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, header},
};
use flate2::{Compression, write::GzEncoder};
use futures_util::StreamExt;

/// whether the request takes a gzipped answer
pub fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|offer| {
            let mut parts = offer.split(';').map(str::trim);
            let named = parts
                .next()
                .is_some_and(|coding| coding.eq_ignore_ascii_case("gzip") || coding == "*");
            let refused = parts
                .filter_map(|part| part.strip_prefix("q="))
                .any(|weight| weight.parse::<f32>() == Ok(0.0));
            named && !refused
        })
}

/// `body` gzipped, each of its frames decodable without the next
pub fn gzip(body: Body) -> Body {
    let encoder = GzEncoder::new(Vec::new(), Compression::fast());
    let frames = body.into_data_stream();
    Body::from_stream(futures_util::stream::unfold(
        Some((frames, encoder)),
        |state| async move {
            let (mut frames, mut encoder) = state?;
            let frame = match frames.next().await {
                Some(Ok(frame)) => frame,
                Some(Err(error)) => return Some((Err(std::io::Error::other(error)), None)),
                None => return Some((encoder.finish().map(Bytes::from), None)),
            };
            // a flush ends the block and pads it to a byte, so the frame
            // is out whole; the encoder goes on with what it has seen
            let written = encoder.write_all(&frame).and_then(|()| encoder.flush());
            let written = written.map(|()| Bytes::from(std::mem::take(encoder.get_mut())));
            Some((written, Some((frames, encoder))))
        },
    ))
}
