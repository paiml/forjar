//! FJ-SERVERLESS-001 W17: SQS JSON protocol front, JSONL journal, and loopback HTTP server.

use super::{LocalQueueBroker, QueueConfig, QueueError, SendRequest};
use crate::core::error::ForjarError;
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::{error::Error, fmt};

type Res<T> = Result<T, SqsFrontError>;
const DEFAULT_URL: &str = "http://127.0.0.1:4566";

/// Typed error taxonomy for the local SQS front, JSONL journal, and loopback HTTP listener.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SqsFrontError {
    UnknownAction(String),
    InvalidRequest(String),
    Queue(QueueError),
    NonLoopbackBind(IpAddr),
    Io(String),
}

impl fmt::Display for SqsFrontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownAction(a) => write!(f, "unknown SQS action '{a}'"),
            Self::InvalidRequest(m) => write!(f, "invalid SQS request: {m}"),
            Self::Queue(e) => write!(f, "{e}"),
            Self::NonLoopbackBind(ip) => write!(f, "refusing non-loopback bind '{ip}'"),
            Self::Io(m) => write!(f, "SQS front I/O error: {m}"),
        }
    }
}

impl Error for SqsFrontError {}
impl From<QueueError> for SqsFrontError {
    fn from(e: QueueError) -> Self {
        Self::Queue(e)
    }
}
impl From<io::Error> for SqsFrontError {
    fn from(e: io::Error) -> Self {
        Self::Io(e.to_string())
    }
}
impl From<serde_json::Error> for SqsFrontError {
    fn from(e: serde_json::Error) -> Self {
        Self::InvalidRequest(e.to_string())
    }
}
impl From<SqsFrontError> for ForjarError {
    fn from(e: SqsFrontError) -> Self {
        match &e {
            SqsFrontError::Io(_) => ForjarError::connection(e.to_string()),
            _ => ForjarError::validation(e.to_string()),
        }
    }
}

/// SQS JSON protocol dispatcher backed by [`LocalQueueBroker`] with optional JSONL journal.
#[derive(Debug, Default)]
pub struct SqsFront {
    pub broker: LocalQueueBroker,
    journal: Option<PathBuf>,
    moves: Vec<Value>,
}

impl SqsFront {
    pub fn new(broker: LocalQueueBroker) -> Self {
        Self {
            broker,
            ..Self::default()
        }
    }
    pub fn with_journal(mut self, path: impl Into<PathBuf>) -> Self {
        self.journal = Some(path.into());
        self
    }
    pub fn default_journal_path(name: &str) -> PathBuf {
        PathBuf::from("state/local/queues").join(format!("{name}.jsonl"))
    }
    /// Replay a JSONL journal into a fresh broker configured with `configs`.
    pub fn replay_journal(path: &Path, configs: Vec<QueueConfig>) -> Res<Self> {
        let mut b = LocalQueueBroker::new();
        configs.into_iter().try_for_each(|c| b.create_queue(c))?;
        let mut f = Self::new(b);
        for l in fs::read_to_string(path)?.lines() {
            if !l.trim().is_empty() {
                let (ts, act, body): (u64, String, Value) = serde_json::from_str(l)?;
                f.dispatch(&act, &body, ts)?;
            }
        }
        Ok(f.with_journal(path))
    }
    /// Dispatch an SQS action (`AmazonSQS.<Action>` or `<Action>`) with JSON `body` at `now_s`.
    pub fn dispatch(&mut self, target: &str, body: &Value, now_s: u64) -> Res<Value> {
        let act = target.strip_prefix("AmazonSQS.").unwrap_or(target);
        let pair = self.dispatch_data(act, body, now_s)?;
        let (resp, mutate) = pair.map_or_else(|| self.dispatch_meta(act, body, now_s), Ok)?;
        if mutate {
            self.append_journal(act, body, now_s)?;
        }
        Ok(resp)
    }
    fn dispatch_data(&mut self, a: &str, b: &Value, t: u64) -> Res<Option<(Value, bool)>> {
        Ok(Some(match a {
            "SendMessage" => {
                let o = self.broker.send(&qname(b)?, parse_send(b)?, t)?;
                let v = json!({"MessageId": o.message_id, "Deduplicated": o.deduplicated});
                (v, true)
            }
            "SendMessageBatch" => (self.send_batch(b, t)?, true),
            "ReceiveMessage" => self.receive(b, t)?,
            "DeleteMessage" => {
                let (q, h) = (qname(b)?, req_str(b, "ReceiptHandle")?);
                self.broker.ack(&q, h, t)?;
                (json!({}), true)
            }
            "ChangeMessageVisibility" => {
                let v = b["VisibilityTimeout"].as_u64().ok_or_else(|| bad("vis"))?;
                let (q, h) = (qname(b)?, req_str(b, "ReceiptHandle")?);
                self.broker.change_visibility(&q, h, v, t)?;
                (json!({}), true)
            }
            _ => return Ok(None),
        }))
    }
    fn dispatch_meta(&mut self, a: &str, b: &Value, t: u64) -> Res<(Value, bool)> {
        match a {
            "GetQueueAttributes" => {
                let q = qname(b)?;
                let (st, c) = (self.broker.stats(&q, t)?, self.broker.queue_config(&q)?);
                let a = json!({"ApproximateNumberOfMessages": st.ready.to_string(), "ApproximateNumberOfMessagesNotVisible": st.in_flight.to_string(), "VisibilityTimeout": c.visibility_timeout_s.to_string(), "FifoQueue": c.fifo.to_string()});
                Ok((json!({"Attributes": a}), false))
            }
            "GetQueueUrl" => {
                let n = req_str(b, "QueueName")?;
                self.broker.queue_config(n)?;
                Ok((json!({"QueueUrl": format!("{DEFAULT_URL}/{n}")}), false))
            }
            "StartMessageMoveTask" => Ok((self.start_move(b, t)?, true)),
            "ListMessageMoveTasks" => {
                let flt = b["SourceArn"].as_str();
                let ok = |m: &&Value| flt.is_none_or(|f| m["SourceArn"].as_str() == Some(f));
                let res: Vec<Value> = self.moves.iter().filter(ok).cloned().collect();
                Ok((json!({"Results": res}), false))
            }
            _ => Err(SqsFrontError::UnknownAction(a.into())),
        }
    }
    fn send_batch(&mut self, b: &Value, t: u64) -> Res<Value> {
        let q = qname(b)?;
        let arr = b["Entries"].as_array().ok_or_else(|| bad("Entries"))?;
        let mut ok = Vec::with_capacity(arr.len());
        for e in arr {
            let o = self.broker.send(&q, parse_send(e)?, t)?;
            ok.push(json!({"Id": req_str(e, "Id")?, "MessageId": o.message_id}));
        }
        Ok(json!({"Successful": ok, "Failed": []}))
    }
    fn receive(&mut self, b: &Value, t: u64) -> Res<(Value, bool)> {
        let lim = usize::try_from(b["MaxNumberOfMessages"].as_u64().unwrap_or(1)).unwrap_or(10);
        let msgs = self.broker.receive(&qname(b)?, lim, t)?;
        let items: Vec<Value> = msgs
            .iter()
            .map(|m| json!({"MessageId": m.message_id, "ReceiptHandle": m.receipt_handle, "Body": m.body}))
            .collect();
        Ok((json!({"Messages": items}), !msgs.is_empty()))
    }
    fn start_move(&mut self, b: &Value, t: u64) -> Res<Value> {
        let (src, dst) = (req_str(b, "SourceArn")?, req_str(b, "DestinationArn")?);
        let lim =
            usize::try_from(b["MaxMessages"].as_u64().unwrap_or(u64::MAX)).unwrap_or(usize::MAX);
        let s = src.rsplit(['/', ':']).next().unwrap_or(src);
        let d = dst.rsplit(['/', ':']).next().unwrap_or(dst);
        let o = self.broker.replay_dlq(s, d, lim, t)?;
        let h = format!("move-{:04}", self.moves.len() + 1);
        self.moves.push(json!({"TaskHandle": h, "SourceArn": src, "DestinationArn": dst, "Status": "COMPLETED", "ApproximateNumberOfMessagesMoved": o.replayed}));
        Ok(json!({"TaskHandle": h, "ApproximateNumberOfMessagesMoved": o.replayed}))
    }
    fn append_journal(&self, action: &str, body: &Value, ts: u64) -> Res<()> {
        if let Some(ref path) = self.journal {
            if let Some(p) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(p)?;
            }
            let mut f = OpenOptions::new().create(true).append(true).open(path)?;
            writeln!(f, "{}", serde_json::to_string(&(ts, action, body))?)?;
        }
        Ok(())
    }
}

/// Loopback-only HTTP/1.1 listener serving SQS JSON requests (`POST /` + `X-Amz-Target`).
#[derive(Debug)]
pub struct SqsLoopbackServer {
    listener: TcpListener,
    pub addr: SocketAddr,
}

impl SqsLoopbackServer {
    /// Bind an HTTP listener, refusing any non-loopback address before touching the socket.
    pub fn bind(addr: SocketAddr) -> Res<Self> {
        if !addr.ip().is_loopback() {
            return Err(SqsFrontError::NonLoopbackBind(addr.ip()));
        }
        let listener = TcpListener::bind(addr)?;
        let addr = listener.local_addr()?;
        Ok(Self { listener, addr })
    }
    /// Accept and serve one SQS JSON HTTP/1.1 POST request against `front`.
    pub fn serve_one(&self, front: &mut SqsFront, now_s: u64) -> Res<()> {
        let (mut s, mut st) = (self.listener.accept()?.0, "200 OK");
        let r = read_http(&mut s).and_then(|(t, b)| front.dispatch(&t, &b, now_s));
        let val = r.unwrap_or_else(|e| {
            st = "400 Bad Request";
            json!({"__type": "Error", "message": e.to_string()})
        });
        let (b, ct) = (val.to_string(), "Content-Type: application/x-amz-json-1.0");
        let n = b.len();
        write!(s, "HTTP/1.1 {st}\r\n{ct}\r\nContent-Length: {n}\r\n\r\n{b}")?;
        Ok(())
    }
}

fn read_http(stream: &mut TcpStream) -> Res<(String, Value)> {
    let (mut rdr, mut tgt, mut len) = (BufReader::new(stream), String::new(), 0usize);
    for l in rdr.by_ref().lines().map_while(Result::ok) {
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "x-amz-target" => tgt = v.trim().into(),
                "content-length" => len = v.trim().parse().map_err(|_| bad("len"))?,
                _ => {}
            }
        }
    }
    if len > 1_048_576 {
        return Err(bad("body exceeds limit"));
    }
    let mut buf = vec![0u8; len];
    rdr.read_exact(&mut buf)?;
    Ok((tgt, serde_json::from_slice(&buf)?))
}

fn bad(m: &str) -> SqsFrontError {
    SqsFrontError::InvalidRequest(m.into())
}
fn req_str<'a>(v: &'a Value, k: &str) -> Res<&'a str> {
    v[k].as_str().ok_or_else(|| bad(k))
}
fn qname(b: &Value) -> Res<String> {
    let raw = b["QueueUrl"].as_str().or_else(|| b["QueueName"].as_str());
    let raw = raw.ok_or_else(|| bad("QueueUrl"))?;
    Ok(raw.rsplit(['/', ':']).next().unwrap_or(raw).into())
}
fn parse_send(v: &Value) -> Res<SendRequest> {
    Ok(SendRequest {
        body: req_str(v, "MessageBody")?.into(),
        group_id: v["MessageGroupId"].as_str().map(String::from),
        dedup_id: v["MessageDeduplicationId"].as_str().map(String::from),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const Q: &str = r#"{"QueueName":"q"}"#;

    fn cfgs() -> Vec<QueueConfig> {
        let mut m = QueueConfig::standard("q");
        (m.max_deliveries, m.dead_letter_queue) = (1, Some("dlq".into()));
        vec![QueueConfig::standard("dlq"), m]
    }
    fn front_dlq() -> SqsFront {
        let mut b = LocalQueueBroker::new();
        cfgs()
            .into_iter()
            .for_each(|c| b.create_queue(c).expect("q"));
        SqsFront::new(b)
    }
    fn c(f: &mut SqsFront, a: &str, s: &str, t: u64) -> Value {
        let v: Value = serde_json::from_str(s).expect("j");
        f.dispatch(a, &v, t).expect(a)
    }

    #[test]
    fn sqs_actions_unknown_and_journal_replay() {
        let mut f = front_dlq();
        let u = c(&mut f, "AmazonSQS.GetQueueUrl", Q, 0);
        assert_eq!(u["QueueUrl"], "http://127.0.0.1:4566/q");
        let s1 = r#"{"QueueUrl":"http://127.0.0.1:4566/q","MessageBody":"m1"}"#;
        assert_eq!(c(&mut f, "SendMessage", s1, 1)["MessageId"], "msg-00000001");
        let sb = r#"{"QueueName":"q","Entries":[{"Id":"1","MessageBody":"m2"},{"Id":"2","MessageBody":"m3"}]}"#;
        let br = c(&mut f, "SendMessageBatch", sb, 2);
        assert_eq!(br["Successful"][1]["Id"], "2");
        let rq = r#"{"QueueName":"q","MaxNumberOfMessages":2}"#;
        let r = c(&mut f, "ReceiveMessage", rq, 3);
        let h0 = r["Messages"][0]["ReceiptHandle"].as_str().expect("0");
        let h1 = r["Messages"][1]["ReceiptHandle"].as_str().expect("1");
        let cv = format!(r#"{{"QueueName":"q","ReceiptHandle":"{h0}","VisibilityTimeout":10}}"#);
        let dl = format!(r#"{{"QueueName":"q","ReceiptHandle":"{h1}"}}"#);
        c(&mut f, "ChangeMessageVisibility", &cv, 4);
        c(&mut f, "DeleteMessage", &dl, 5);
        let a = &c(&mut f, "GetQueueAttributes", Q, 5)["Attributes"];
        assert_eq!(a["ApproximateNumberOfMessages"], "1");
        assert_eq!(a["ApproximateNumberOfMessagesNotVisible"], "1");
        c(&mut f, "GetQueueAttributes", Q, 15);
        let mv = r#"{"SourceArn":"arn:aws:sqs:us-east-1:0:dlq","DestinationArn":"arn:aws:sqs:us-east-1:0:q"}"#;
        let mr = c(&mut f, "StartMessageMoveTask", mv, 16);
        assert_eq!(mr["ApproximateNumberOfMessagesMoved"], 1);
        let la = r#"{"SourceArn":"arn:aws:sqs:us-east-1:0:dlq"}"#;
        let lr = c(&mut f, "ListMessageMoveTasks", la, 16);
        assert_eq!(lr["Results"][0]["Status"], "COMPLETED");
        let e = f.dispatch("AmazonSQS.PurgeQueue", &json!({}), 0);
        let e = e.unwrap_err();
        assert_eq!(e, SqsFrontError::UnknownAction("PurgeQueue".into()));
        assert_eq!(ForjarError::from(e).exit_code(), 3);
        let io_e = SqsFrontError::Io("x".into());
        assert_eq!(ForjarError::from(io_e).exit_code(), 4);
        let dir = tempfile::tempdir().expect("t");
        let jp = dir.path().join("q.jsonl");
        let m = r#"{"QueueName":"q","MessageBody":"a"}"#;
        let mut live = front_dlq().with_journal(&jp);
        assert!(SqsFront::default_journal_path("q").ends_with("q.jsonl"));
        c(&mut live, "SendMessage", m, 1);
        c(&mut live, "SendMessage", m, 2);
        let r = c(&mut live, "ReceiveMessage", Q, 3);
        let h = r["Messages"][0]["ReceiptHandle"].as_str().expect("r");
        let dl = format!(r#"{{"QueueName":"q","ReceiptHandle":"{h}"}}"#);
        c(&mut live, "DeleteMessage", &dl, 4);
        let mut rep = SqsFront::replay_journal(&jp, cfgs()).expect("r");
        let a1 = c(&mut live, "GetQueueAttributes", Q, 5);
        assert_eq!(a1, c(&mut rep, "GetQueueAttributes", Q, 5));
        assert_eq!(live.broker.snapshot("q", 5), rep.broker.snapshot("q", 5));
    }

    #[test]
    fn loopback_guard_and_http_post_round_trip() {
        let bad: SocketAddr = "0.0.0.0:0".parse().expect("bad");
        let err = SqsLoopbackServer::bind(bad).unwrap_err();
        assert!(matches!(err, SqsFrontError::NonLoopbackBind(_)));
        let srv = SqsLoopbackServer::bind("127.0.0.1:0".parse().expect("lo")).expect("bind");
        let (addr, mut f) = (srv.addr, front_dlq());
        let b1 = r#"{"QueueName":"q","MessageBody":"hi"}"#;
        for (tgt, body, t, want) in [
            ("AmazonSQS.SendMessage", b1, 10, "msg-00000001"),
            ("AmazonSQS.ReceiveMessage", Q, 11, "\"Body\":\"hi\""),
            ("AmazonSQS.Bogus", "{}", 12, "400 Bad Request"),
        ] {
            let h = std::thread::spawn(move || {
                let mut s = TcpStream::connect(addr).expect("c");
                let n = body.len();
                let hdr = format!("POST / HTTP/1.1\r\nX-Amz-Target: {tgt}\r\nContent-Length: {n}");
                write!(s, "{hdr}\r\n\r\n{body}").expect("w");
                io::read_to_string(s).expect("r")
            });
            srv.serve_one(&mut f, t).expect("serve");
            assert!(h.join().expect("join").contains(want));
        }
    }
}
