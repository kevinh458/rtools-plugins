use serde::{Deserialize, Serialize};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, BufRead, Write};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Deserialize)]
#[serde(tag = "method", rename_all = "snake_case")]
enum Request {
    Query {
        #[serde(default)]
        query: String,
    },
    Execute {
        #[serde(default)]
        payload: String,
    },
}

#[derive(Serialize)]
struct QueryItem {
    id: String,
    title: String,
    subtitle: String,
    badge: String,
    payload: String,
}

#[derive(Serialize, Default)]
struct Response {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    items: Vec<QueryItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    copy_text: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    hide_window: bool,
}

fn is_false(v: &bool) -> bool {
    !*v
}

struct Rng(u64, u64);

impl Rng {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id() as u64;
        let h1 = RandomState::new().build_hasher().finish();
        let h2 = RandomState::new().build_hasher().finish();
        let s0 = (nanos as u64) ^ h1 ^ pid.rotate_left(17);
        let s1 = ((nanos >> 64) as u64) ^ h2 ^ 0x9e37_79b9_7f4a_7c15;
        Self(s0 | 1, s1 | 1)
    }

    fn next_u64(&mut self) -> u64 {
        // xorshift128+
        let mut s1 = self.0;
        let s0 = self.1;
        self.0 = s0;
        s1 ^= s1 << 23;
        s1 ^= s1 >> 17;
        s1 ^= s0;
        s1 ^= s0 >> 26;
        self.1 = s1;
        self.0.wrapping_add(self.1)
    }

    fn uuid_v4(&mut self) -> String {
        let mut b = [0u8; 16];
        b[0..8].copy_from_slice(&self.next_u64().to_le_bytes());
        b[8..16].copy_from_slice(&self.next_u64().to_le_bytes());
        // RFC 4122 version 4 & variant 1
        b[6] = (b[6] & 0x0f) | 0x40;
        b[8] = (b[8] & 0x3f) | 0x80;
        format!(
            "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            b[0], b[1], b[2], b[3],
            b[4], b[5],
            b[6], b[7],
            b[8], b[9],
            b[10], b[11], b[12], b[13], b[14], b[15]
        )
    }

    fn short_id(&mut self, len: usize) -> String {
        const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let mut out = String::with_capacity(len);
        for _ in 0..len {
            let idx = (self.next_u64() as usize) % ALPHABET.len();
            out.push(ALPHABET[idx] as char);
        }
        out
    }
}

fn main() {
    let stdin = io::stdin();
    let mut line = String::new();
    if stdin.lock().read_line(&mut line).is_err() || line.trim().is_empty() {
        return;
    }

    let resp = match serde_json::from_str::<Request>(line.trim()) {
        Ok(Request::Query { query }) => {
            let mut rng = Rng::new();
            let u1 = rng.uuid_v4();
            let simple = u1.replace('-', "");
            let upper = u1.to_uppercase();
            let short = rng.short_id(16);

            let mut items = Vec::new();
            if let Ok(n) = query.trim().parse::<usize>()
                && (2..=50).contains(&n)
            {
                let batch: Vec<String> = (0..n).map(|_| rng.uuid_v4()).collect();
                let joined = batch.join("\n");
                items.push(QueryItem {
                    id: "uuid-batch".into(),
                    title: format!("批量生成 {n} 个 UUID v4"),
                    subtitle: format!("首个示例：{}（回车复制全部 {n} 行）", batch[0]),
                    badge: format!("x{n}"),
                    payload: joined,
                });
            }

            items.push(QueryItem {
                id: "uuid-v4".into(),
                title: u1.clone(),
                subtitle: "标准 UUID v4（回车复制）".into(),
                badge: "UUID v4".into(),
                payload: u1,
            });
            items.push(QueryItem {
                id: "uuid-simple".into(),
                title: simple.clone(),
                subtitle: "32 位无横杠 UUID（回车复制）".into(),
                badge: "Simple".into(),
                payload: simple,
            });
            items.push(QueryItem {
                id: "uuid-upper".into(),
                title: upper.clone(),
                subtitle: "大写标准 UUID v4（回车复制）".into(),
                badge: "UPPER".into(),
                payload: upper,
            });
            items.push(QueryItem {
                id: "short-id".into(),
                title: short.clone(),
                subtitle: "16 位大小写字母+数字短 ID（回车复制）".into(),
                badge: "Short ID".into(),
                payload: short,
            });

            Response {
                items,
                ..Default::default()
            }
        }
        Ok(Request::Execute { payload }) => {
            let preview: String = payload.lines().next().unwrap_or(&payload).chars().take(40).collect();
            let line_cnt = payload.lines().count();
            let msg = if line_cnt > 1 {
                format!("已复制 {line_cnt} 个 UUID 到剪贴板")
            } else {
                format!("已复制：{preview}")
            };
            Response {
                copy_text: Some(payload),
                message: Some(msg),
                hide_window: true,
                ..Default::default()
            }
        }
        Err(e) => Response {
            message: Some(format!("插件请求解析失败: {e}")),
            ..Default::default()
        },
    };

    if let Ok(json) = serde_json::to_string(&resp) {
        let mut out = io::stdout().lock();
        let _ = writeln!(out, "{json}");
        let _ = out.flush();
    }
}
