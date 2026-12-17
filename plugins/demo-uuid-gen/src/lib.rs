use rtools_plugin_sdk::export_wasm_list_plugin;
use rtools_plugin_sdk::wasm::host_random_u64;
use serde::{Deserialize, Serialize};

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

fn uuid_v4() -> String {
    let mut b = [0u8; 16];
    b[0..8].copy_from_slice(&host_random_u64().to_le_bytes());
    b[8..16].copy_from_slice(&host_random_u64().to_le_bytes());
    // RFC 4122 version 4 & variant 1
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13],
        b[14], b[15]
    )
}

fn short_id(len: usize) -> String {
    const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut out = String::with_capacity(len);
    for _ in 0..len {
        let idx = (host_random_u64() as usize) % ALPHABET.len();
        out.push(ALPHABET[idx] as char);
    }
    out
}

fn handle(req_json: &str) -> String {
    let resp = match serde_json::from_str::<Request>(req_json.trim()) {
        Ok(Request::Query { query }) => {
            let u1 = uuid_v4();
            let simple = u1.replace('-', "");
            let upper = u1.to_uppercase();
            let short = short_id(16);

            let mut items = Vec::new();
            if let Ok(n) = query.trim().parse::<usize>()
                && (2..=50).contains(&n)
            {
                let batch: Vec<String> = (0..n).map(|_| uuid_v4()).collect();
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
            let preview: String = payload
                .lines()
                .next()
                .unwrap_or(&payload)
                .chars()
                .take(40)
                .collect();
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

    serde_json::to_string(&resp).unwrap_or_else(|_| "{}".to_string())
}

export_wasm_list_plugin!(handle);
