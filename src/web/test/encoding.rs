//! streams and answers, compressed

use std::{io::Write, time::Duration};

use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, HeaderValue, StatusCode, header},
};
use flate2::write::GzDecoder;
use http_body_util::BodyExt;
use tokio::sync::mpsc;

use super::{
    daemon::Daemon,
    log::{Log, broken_build},
    sse::{body, get, viewer},
};
use crate::{
    common::model::Phase,
    web::{
        encoding::{accepts_gzip, gzip},
        site::{Access, Settings, Site},
    },
};

/// what a browser has decoded of a gzipped stream so far
struct Browser {
    decoder: GzDecoder<Vec<u8>>,
    body: Body,
}

impl Browser {
    fn of(body: Body) -> Self {
        Self {
            decoder: GzDecoder::new(Vec::new()),
            body,
        }
    }

    /// what the next write on the wire decodes to, without waiting for more
    async fn read(&mut self) -> Option<String> {
        let frame = tokio::time::timeout(Duration::from_secs(5), self.body.frame())
            .await
            .expect("a frame is held back")?;
        let data = frame.unwrap().into_data().unwrap();
        self.decoder.write_all(&data).unwrap();
        self.decoder.flush().unwrap();
        let text = std::mem::take(self.decoder.get_mut());
        Some(String::from_utf8(text).unwrap())
    }
}

#[tokio::test]
async fn a_frame_is_whole_the_moment_it_is_written() {
    let (frames, received) = mpsc::channel::<Bytes>(1);
    let plain = Body::from_stream(futures_util::stream::unfold(
        received,
        |mut received| async move {
            let frame = received.recv().await?;
            Some((Ok::<_, std::convert::Infallible>(frame), received))
        },
    ));
    let mut browser = Browser::of(gzip(plain));

    let long = "sprocket ".repeat(10_000);
    let sent = ["event: a\n\n", ":\n\n", &long, "x", "event: b\n\n"];
    for frame in sent {
        // nothing is sent after it until it was read
        frames.send(Bytes::from(frame.to_owned())).await.unwrap();
        assert_eq!(browser.read().await.as_deref(), Some(frame));
    }
    drop(frames);
    assert_eq!(browser.read().await.as_deref(), Some(""), "the trailer");
    assert_eq!(browser.read().await, None);
}

fn site(daemon: &Daemon) -> Site {
    let source = daemon.source();
    Site::start(
        source.hosts(),
        source,
        Settings {
            web_dir: None,
            served_by: "lab".parse().unwrap(),
            access: Access::Open(viewer()),
            push: None,
            control: false,
        },
    )
}

const GZIP: (&str, &str) = ("accept-encoding", "gzip, deflate, br, zstd");

#[tokio::test]
async fn both_streams_reach_a_browser_gzipped_and_at_once() {
    let daemon = Daemon::start().await;
    let mut log = Log::started();
    log.phase(Phase::Building);
    daemon.write(7, log.frames.clone());
    let site = site(&daemon);

    let live = "/api/machines/harbor/jobs/7/log/live";
    for (path, first) in [("/api/stream", "event: snapshot"), (live, "event: lines")] {
        let response = get(&site.router, path, &[GZIP]).await;
        assert_eq!(response.status(), StatusCode::OK);
        let headers = response.headers();
        assert_eq!(headers[header::CONTENT_ENCODING], "gzip", "{path}");
        assert_eq!(headers[header::CONTENT_TYPE], "text/event-stream");
        assert_eq!(headers[header::VARY], "accept-encoding");
        let mut browser = Browser::of(response.into_body());
        let text = browser.read().await.unwrap();
        assert!(text.contains(first), "{path}: {text}");
        assert!(text.ends_with("\n\n"), "{path}: a message cut short");

        if path == live {
            let id = log.builds("sprocket-1.2");
            log.output(id, "hot off the forge");
            daemon.write(7, log.frames[2..].to_vec());
            let mut text = browser.read().await.unwrap();
            while !text.contains("hot off the forge") {
                text = browser.read().await.unwrap();
            }
        }

        let plain = get(&site.router, path, &[]).await;
        assert!(!plain.headers().contains_key(header::CONTENT_ENCODING));
    }
}

#[tokio::test]
async fn an_answer_worth_it_is_compressed() {
    let daemon = Daemon::start().await;
    daemon.write(7, broken_build(true).frames);
    let site = site(&daemon);
    let path = "/api/machines/harbor/jobs/7/log";

    let plain = get(&site.router, path, &[]).await;
    assert!(!plain.headers().contains_key(header::CONTENT_ENCODING));
    let plain = body(plain).await;
    for (accepts, encoding) in [("gzip", "gzip"), ("gzip, br", "br")] {
        let response = get(&site.router, path, &[("accept-encoding", accepts)]).await;
        assert_eq!(response.headers()[header::CONTENT_ENCODING], encoding);
        let sent = response.into_body().collect().await.unwrap().to_bytes();
        assert!(sent.len() * 2 < plain.len(), "{encoding}: {}", sent.len());
    }

    let small = get(&site.router, "/api/hello", &[GZIP]).await;
    assert!(!small.headers().contains_key(header::CONTENT_ENCODING));
}

#[test]
fn gzip_goes_only_to_who_takes_it() {
    let cases = [
        ("gzip", true),
        ("br, GZIP;q=0.8", true),
        ("*", true),
        ("br", false),
        ("gzip;q=0", false),
        ("gzip; q=0.0", false),
        ("", false),
    ];
    for (accepts, takes) in cases {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::ACCEPT_ENCODING,
            HeaderValue::from_str(accepts).unwrap(),
        );
        assert_eq!(accepts_gzip(&headers), takes, "{accepts:?}");
    }
    assert!(!accepts_gzip(&HeaderMap::new()));
}
