//! Yahoo's live stream of prices. It is the one keyless service that carries
//! the overnight price. Each message is a small record in the protocol buffers
//! format, written in base64 inside a line of JSON.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::time::Duration;
use stocrates_core::market::{Feed, Hours, Live, Tick, night};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const ADDRESS: &str = "wss://streamer.finance.yahoo.com/?version=2";
/// After this long with nothing heard the connection is asked whether it is
/// still there, and after as long again it is taken for lost.
const QUIET: Duration = Duration::from_secs(45);
/// The wait before the first connection. Someone who goes quickly through what
/// a search found asks for other symbols each time, and only the last are
/// connected for.
const FIRST_WAIT: Duration = Duration::from_millis(400);
/// The wait after a connection is lost, and the longest it grows to while
/// none can be made.
const NEXT_WAIT: Duration = Duration::from_secs(2);
const LONGEST_WAIT: Duration = Duration::from_secs(60);

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// One value of a record.
enum Value<'a> {
    Whole(u64),
    Single(f32),
    Bytes(&'a [u8]),
}

fn whole(bytes: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *bytes.get(*at)?;
        *at += 1;
        value |= u64::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// The fields of a record, by number. Reading stops at anything it does not
/// know how to pass over.
fn fields(bytes: &[u8]) -> Vec<(u64, Value<'_>)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let Some(key) = whole(bytes, &mut at) else {
            break;
        };
        let value = match key & 7 {
            0 => whole(bytes, &mut at).map(Value::Whole),
            1 => {
                at += 8;
                (at <= bytes.len()).then_some(Value::Bytes(&[]))
            }
            2 => whole(bytes, &mut at).and_then(|length| {
                let end = at.checked_add(usize::try_from(length).ok()?)?;
                let part = bytes.get(at..end)?;
                at = end;
                Some(Value::Bytes(part))
            }),
            5 => bytes.get(at..at + 4).map(|part| {
                at += 4;
                Value::Single(f32::from_le_bytes([part[0], part[1], part[2], part[3]]))
            }),
            _ => None,
        };
        let Some(value) = value else {
            break;
        };
        found.push((key >> 3, value));
    }
    found
}

/// A whole number that can be negative, as the format writes one.
fn signed(value: u64) -> i64 {
    ((value >> 1) as i64) ^ -((value & 1) as i64)
}

/// The session of a price. The stream says so with a number, and gives no
/// number for the night that is documented, so by night New York's clock
/// decides. A market that never closes is always in regular hours.
fn hours_of(code: Option<u64>, at: i64) -> Hours {
    let by_night = night::start_of(at).is_some();
    match code {
        Some(1) => Hours::Regular,
        _ if by_night => Hours::Overnight,
        Some(2) => Hours::Post,
        // A record leaves a number out when it is 0, which is the pre-market.
        Some(0) | None => Hours::Pre,
        Some(_) => {
            let clock = time::OffsetDateTime::from_unix_timestamp(at)
                .map(stocrates_core::dates::in_new_york)
                .map_or(12, |moment| moment.hour());
            if clock < 12 { Hours::Pre } else { Hours::Post }
        }
    }
}

/// The price in one line of the stream, when it holds one.
pub fn read(line: &str) -> Option<Tick> {
    #[derive(Deserialize)]
    struct Line {
        #[serde(rename = "type")]
        kind: String,
        message: Option<String>,
    }
    let line: Line = serde_json::from_str(line).ok()?;
    if line.kind != "pricing" {
        return None;
    }
    let bytes = STANDARD.decode(line.message?).ok()?;
    record(&bytes)
}

fn record(bytes: &[u8]) -> Option<Tick> {
    let (mut symbol, mut price, mut at, mut code) = (None, None, None, None);
    let (mut volume, mut high, mut low) = (None, None, None);
    let (mut previous, mut change) = (None, None);
    let positive = |n: f32| (n > 0.0).then(|| clean(n));
    for (number, value) in fields(bytes) {
        match (number, value) {
            (1, Value::Bytes(text)) => symbol = std::str::from_utf8(text).ok(),
            (2, Value::Single(n)) => price = positive(n),
            (3, Value::Whole(n)) => at = Some(signed(n) / 1000),
            (7, Value::Whole(n)) => code = Some(n),
            (9, Value::Whole(n)) => volume = Some(signed(n) as f64).filter(|v| *v > 0.0),
            (10, Value::Single(n)) => high = positive(n),
            (11, Value::Single(n)) => low = positive(n),
            (12, Value::Single(n)) => change = Some(clean(n)),
            (16, Value::Single(n)) => previous = positive(n),
            _ => {}
        }
    }
    let (at, price) = (at?, price?);
    let hours = hours_of(code, at);
    // In regular hours the change is against the close before, so the first
    // price of a day brings the close it is measured against.
    let measured = change
        .filter(|_| hours == Hours::Regular)
        .map(|change| price - change)
        .filter(|before| *before > 0.0);
    Some(Tick {
        symbol: symbol?.to_string(),
        price,
        at,
        hours,
        volume,
        high,
        low,
        previous_close: previous.or(measured),
    })
}

/// A price as it was before it was squeezed into a 32-bit number: the nearest
/// number with seven digits, which is all such a number holds.
fn clean(n: f32) -> f64 {
    format!("{n}").parse().unwrap_or(f64::from(n))
}

/// Chooses the encryption library the app's connections use. Two are built in,
/// because `hypersdk` brings one of its own, and `rustls` refuses to choose
/// between two by itself. It can be called more than once.
pub(crate) fn one_library() {
    // It fails when one was chosen before, which is as good.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

enum Line {
    Down { wait: Duration },
    Up { socket: Box<Socket>, asked: bool },
}

async fn connect(address: &str, symbols: &[String]) -> Option<Socket> {
    one_library();
    let mut request = address.into_client_request().ok()?;
    request.headers_mut().insert(
        "User-Agent",
        HeaderValue::from_static(concat!("stocrates/", env!("CARGO_PKG_VERSION"))),
    );
    let connecting = tokio_tungstenite::connect_async(request);
    let (mut socket, _) = tokio::time::timeout(Duration::from_secs(15), connecting)
        .await
        .ok()?
        .ok()?;
    let ask = serde_json::json!({ "subscribe": symbols }).to_string();
    socket.send(Message::text(ask)).await.ok()?;
    Some(socket)
}

/// The prices of the given symbols as they are made. A connection that is
/// lost is made again, after a wait that grows to a minute.
pub fn live(symbols: Vec<String>) -> Live {
    live_at(ADDRESS.to_string(), symbols)
}

fn live_at(address: String, symbols: Vec<String>) -> Live {
    let start = ((address, symbols), Line::Down { wait: FIRST_WAIT });
    Box::pin(futures_util::stream::unfold(
        start,
        |(asks, mut line)| async move {
            loop {
                line = match line {
                    Line::Down { wait } => {
                        tokio::time::sleep(wait).await;
                        match connect(&asks.0, &asks.1).await {
                            Some(socket) => {
                                let up = Line::Up {
                                    socket: Box::new(socket),
                                    asked: false,
                                };
                                return Some((Feed::Connected, (asks, up)));
                            }
                            None => Line::Down {
                                wait: (wait * 2).clamp(NEXT_WAIT, LONGEST_WAIT),
                            },
                        }
                    }
                    Line::Up { mut socket, asked } => {
                        let lost =
                            |asks| Some((Feed::Lost, (asks, Line::Down { wait: NEXT_WAIT })));
                        match tokio::time::timeout(QUIET, socket.next()).await {
                            Ok(Some(Ok(Message::Text(text)))) => {
                                let tick = read(&text);
                                let up = Line::Up {
                                    socket,
                                    asked: false,
                                };
                                match tick {
                                    Some(tick) => return Some((Feed::Price(tick), (asks, up))),
                                    None => up,
                                }
                            }
                            Ok(Some(Ok(Message::Close(_)) | Err(_)) | None) => {
                                return lost(asks);
                            }
                            Ok(Some(Ok(_))) => Line::Up {
                                socket,
                                asked: false,
                            },
                            // Nothing heard. By night and at weekends that is
                            // usual, so the connection is asked first.
                            Err(_) if asked => return lost(asks),
                            Err(_) => match socket.send(Message::Ping(Vec::new().into())).await {
                                Ok(()) => Line::Up {
                                    socket,
                                    asked: true,
                                },
                                Err(_) => return lost(asks),
                            },
                        }
                    }
                };
            }
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    fn number(mut n: u64) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let byte = (n & 0x7F) as u8;
            n >>= 7;
            if n == 0 {
                out.push(byte);
                return out;
            }
            out.push(byte | 0x80);
        }
    }

    /// A made-up record in the stream's format.
    fn made(symbol: &str, price: f32, at: i64, code: Option<u64>) -> Vec<u8> {
        let mut out = vec![0x0A, symbol.len() as u8];
        out.extend(symbol.as_bytes());
        out.push(0x15);
        out.extend(price.to_le_bytes());
        out.push(0x18);
        out.extend(number(((at * 1000) as u64) << 1));
        if let Some(code) = code {
            out.push(0x38);
            out.extend(number(code));
        }
        // A field this reader does not use, and the volume.
        out.extend([0x22, 3, b'U', b'S', b'D', 0x48]);
        out.extend(number(1_234 << 1));
        // The change in the price.
        out.push(0x65);
        out.extend(1.02f32.to_le_bytes());
        out
    }

    fn line(record: &[u8]) -> String {
        format!(
            r#"{{"type":"pricing","message":"{}"}}"#,
            STANDARD.encode(record)
        )
    }

    #[test]
    fn a_line_of_the_stream_is_read() {
        let at = datetime!(2026-12-28 10:30 -5).unix_timestamp();
        let tick = read(&line(&made("SAMPLEA", 141.83, at, Some(1)))).unwrap();
        assert_eq!(tick.symbol, "SAMPLEA");
        // The price is the one that was sent, without the noise of 32 bits.
        assert_eq!(tick.price, 141.83);
        assert_eq!((tick.at, tick.hours), (at, Hours::Regular));
        assert_eq!(tick.volume, Some(1_234.0));
        assert!((tick.previous_close.unwrap() - 140.81).abs() < 1e-9);
        // Outside regular hours the change is not against that close.
        let after = datetime!(2026-12-28 17:30 -5).unix_timestamp();
        let after = read(&line(&made("SAMPLEA", 141.83, after, Some(2)))).unwrap();
        assert_eq!((after.hours, after.previous_close), (Hours::Post, None));
        for not_a_price in [
            r#"{"type":"heartbeat"}"#,
            "not json",
            r#"{"type":"pricing","message":"%%%"}"#,
            r#"{"type":"pricing","message":""}"#,
        ] {
            assert_eq!(read(not_a_price), None, "{not_a_price}");
        }
        // A record that is cut short does not bring the reader down.
        let whole = made("SAMPLEA", 141.83, at, Some(1));
        for end in 0..whole.len() {
            let _ = record(&whole[..end]);
        }
    }

    #[test]
    fn the_session_comes_from_the_streams_number_and_by_night_from_the_clock() {
        let hours =
            |code: Option<u64>, at: time::OffsetDateTime| hours_of(code, at.unix_timestamp());
        let evening = datetime!(2026-12-27 21:00 -5);
        // Whatever number the night has, it is the night.
        for code in [None, Some(0), Some(2), Some(3), Some(4), Some(9)] {
            assert_eq!(hours(code, evening), Hours::Overnight, "{code:?}");
        }
        // A market that never closes is in regular hours by night too.
        assert_eq!(hours(Some(1), evening), Hours::Regular);
        assert_eq!(hours(None, datetime!(2026-12-28 07:00 -5)), Hours::Pre);
        // On a half day the after-hours begin at one.
        assert_eq!(hours(Some(2), datetime!(2026-12-24 13:05 -5)), Hours::Post);
        assert_eq!(hours(Some(3), datetime!(2026-12-28 17:00 -5)), Hours::Post);
        assert_eq!(hours(Some(3), datetime!(2026-12-28 07:00 -5)), Hours::Pre);
    }

    #[test]
    fn an_encryption_library_is_chosen_before_a_connection_is_made() {
        one_library();
        one_library();
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
    }

    #[test]
    fn signed_numbers_are_read_as_the_format_writes_them() {
        assert_eq!([signed(0), signed(1), signed(2), signed(3)], [0, -1, 1, -2]);
    }

    /// A made-up stream on this computer. Each connection is sent these lines, and
    /// is closed after them. It gives what it was asked.
    async fn streamer(
        connections: Vec<Vec<Message>>,
    ) -> (String, tokio::sync::mpsc::UnboundedReceiver<String>) {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("ws://{}/", server.local_addr().unwrap());
        let (heard, asked) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            for lines in connections {
                let (line, _) = server.accept().await.unwrap();
                let mut socket = tokio_tungstenite::accept_async(line).await.unwrap();
                let Some(Ok(Message::Text(text))) = socket.next().await else {
                    continue;
                };
                heard.send(text.to_string()).unwrap();
                for line in lines {
                    socket.send(line).await.unwrap();
                }
                let _ = socket.close(None).await;
            }
        });
        (address, asked)
    }

    #[tokio::test]
    async fn the_stream_is_asked_for_its_symbols_again_after_a_loss() {
        let at = datetime!(2026-12-28 10:30 -5).unix_timestamp();
        let price = |amount: f32| Message::text(line(&made("SAMPLEA", amount, at, Some(1))));
        let (address, mut asked) = streamer(vec![
            // What is no price is passed over.
            vec![
                Message::text("not a price"),
                Message::Ping(Vec::new().into()),
                price(141.5),
            ],
            vec![price(142.5)],
        ])
        .await;
        let mut live = live_at(address, vec!["SAMPLEA".to_string(), "^GSPC".to_string()]);
        let mut heard = Vec::new();
        while heard.len() < 5 {
            heard.push(match live.next().await.unwrap() {
                Feed::Connected => "connected".to_string(),
                Feed::Price(tick) => format!("{} {}", tick.symbol, tick.price),
                Feed::Lost => "lost".to_string(),
            });
        }
        assert_eq!(
            heard,
            [
                "connected",
                "SAMPLEA 141.5",
                "lost",
                "connected",
                "SAMPLEA 142.5"
            ]
        );
        for _ in 0..2 {
            let ask = asked.recv().await.unwrap();
            assert_eq!(ask, r#"{"subscribe":["SAMPLEA","^GSPC"]}"#);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_that_cannot_be_made_is_tried_ever_more_seldom() {
        // Nobody is there, and the clock runs as fast as the waits do.
        let mut live = live_at("ws://127.0.0.1:9/".to_string(), Vec::new());
        let nothing = tokio::time::timeout(Duration::from_secs(600), live.next()).await;
        assert!(nothing.is_err());
    }
}
