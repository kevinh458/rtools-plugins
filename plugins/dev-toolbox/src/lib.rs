mod tools;
mod ui;
mod util;

use rtools_plugin_sdk::export_wasm_panel_plugin;
use rtools_plugin_sdk::panel::{BadgeVariant, NodeStyle, PanelNode, PanelView, clickable_row, col, row, sep, spacer};
use rtools_plugin_sdk::wasm::{WasmPanelApp, WasmPanelHost};

use tools::codec_tools::{AsciiState, Base64State, HexState, UnicodeState, UrlState};
use tools::convert_tools::{ComplementState, CronState, RadixState, SqlState, SubnetState, UnitState};
use tools::crypto_tool::CryptoState;
use tools::diff_tool::DiffState;
use tools::hash_tool::HashState;
use tools::json_tool::JsonState;
use tools::jwt_tool::JwtState;
use tools::qr_tool::QrState;
use tools::random_tool::{RandomState, SnowflakeState, UuidState};
use tools::regex_tool::RegexState;
use tools::text_tool::{PinyinState, TextState, VarNameState};
use tools::time_tool::TimeState;
use tools::Tool;
use ui::muted;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ToolId {
    Hash,
    Base64,
    Url,
    Hex,
    Unicode,
    Ascii,
    Radix,
    QrCode,
    Crypto,
    Jwt,
    Complement,
    Text,
    VarName,
    Regex,
    Diff,
    Json,
    Pinyin,
    Time,
    Random,
    Uuid,
    Snowflake,
    Unit,
    Subnet,
    Cron,
    Sql,
}

impl ToolId {
    fn id(self) -> &'static str {
        match self {
            ToolId::Hash => "hash",
            ToolId::Base64 => "base64",
            ToolId::Url => "url",
            ToolId::Hex => "hex",
            ToolId::Unicode => "unicode",
            ToolId::Ascii => "ascii",
            ToolId::Radix => "radix",
            ToolId::QrCode => "qrcode",
            ToolId::Crypto => "crypto",
            ToolId::Jwt => "jwt",
            ToolId::Complement => "complement",
            ToolId::Text => "text",
            ToolId::VarName => "varname",
            ToolId::Regex => "regex",
            ToolId::Diff => "diff",
            ToolId::Json => "json",
            ToolId::Pinyin => "pinyin",
            ToolId::Time => "time",
            ToolId::Random => "random",
            ToolId::Uuid => "uuid",
            ToolId::Snowflake => "snowflake",
            ToolId::Unit => "unit",
            ToolId::Subnet => "subnet",
            ToolId::Cron => "cron",
            ToolId::Sql => "sql",
        }
    }

    fn from_id(s: &str) -> Option<Self> {
        ALL_TOOLS.iter().copied().find(|t| t.id() == s)
    }

    fn name(self) -> &'static str {
        match self {
            ToolId::Hash => "哈希计算",
            ToolId::Base64 => "Base64 编解码",
            ToolId::Url => "URL 编解码",
            ToolId::Hex => "Hex 转换",
            ToolId::Unicode => "Unicode / HTML",
            ToolId::Ascii => "ASCII 转换",
            ToolId::Radix => "进制转换",
            ToolId::QrCode => "二维码生成与解码",
            ToolId::Crypto => "对称加密解密",
            ToolId::Jwt => "JWT 解码",
            ToolId::Complement => "原码/反码/补码",
            ToolId::Text => "文本处理",
            ToolId::VarName => "变量命名转换",
            ToolId::Regex => "正则测试",
            ToolId::Diff => "文本差异对比",
            ToolId::Json => "JSON 工具",
            ToolId::Pinyin => "汉字转拼音",
            ToolId::Time => "时间戳工具",
            ToolId::Random => "随机字符生成",
            ToolId::Uuid => "UUID 生成",
            ToolId::Snowflake => "雪花 ID 生成",
            ToolId::Unit => "单位换算",
            ToolId::Subnet => "IP 子网计算器",
            ToolId::Cron => "Crontab 校验",
            ToolId::Sql => "SQL 参数填充",
        }
    }

    fn desc(self) -> &'static str {
        match self {
            ToolId::Hash => "MD5 / SHA1 / SHA256 / SHA512 / SM3",
            ToolId::Base64 => "UTF-8 文本编码与解码，支持 URL Safe",
            ToolId::Url => "application/x-www-form-urlencoded 编解码",
            ToolId::Hex => "Hex 与字符串 / Base64 互转",
            ToolId::Unicode => "Unicode 转义与 HTML 实体编解码",
            ToolId::Ascii => "字符与 ASCII 码点互转",
            ToolId::Radix => "2-64 进制任意互转",
            ToolId::QrCode => "离线生成二维码字符画，或从图片 Base64 / 拖入图片解码",
            ToolId::Crypto => "AES / DES / 3DES / SM4 / RC4",
            ToolId::Jwt => "离线解析 Header / Payload / 时间声明",
            ToolId::Complement => "二进制原码、反码、补码与十六进制",
            ToolId::Text => "大小写、排序、去重、行号、标点转换",
            ToolId::VarName => "camel / snake / kebab 等命名风格",
            ToolId::Regex => "匹配测试、捕获分组与正则替换",
            ToolId::Diff => "行级与单词级文本差异对比",
            ToolId::Json => "格式化、压缩、转义、Query 互转",
            ToolId::Pinyin => "汉字转拼音（声调 / 首字母）",
            ToolId::Time => "时间戳双向转换与时区、时长计算",
            ToolId::Random => "自定义字符集随机字符串",
            ToolId::Uuid => "批量生成 UUID v4",
            ToolId::Snowflake => "64 位雪花算法 ID 批量生成（41+5+5+12）",
            ToolId::Unit => "长度 / 质量 / 温度等常用单位换算",
            ToolId::Subnet => "CIDR / 掩码 / 网络地址计算",
            ToolId::Cron => "解析 Cron 表达式并预测执行时间",
            ToolId::Sql => "MyBatis 日志参数回填生成可执行 SQL",
        }
    }
}

const ALL_TOOLS: &[ToolId] = &[
    ToolId::Hash,
    ToolId::Base64,
    ToolId::Url,
    ToolId::Hex,
    ToolId::Unicode,
    ToolId::Ascii,
    ToolId::Radix,
    ToolId::QrCode,
    ToolId::Crypto,
    ToolId::Jwt,
    ToolId::Complement,
    ToolId::Text,
    ToolId::VarName,
    ToolId::Regex,
    ToolId::Diff,
    ToolId::Json,
    ToolId::Pinyin,
    ToolId::Time,
    ToolId::Random,
    ToolId::Uuid,
    ToolId::Snowflake,
    ToolId::Unit,
    ToolId::Subnet,
    ToolId::Cron,
    ToolId::Sql,
];

const GROUPS: &[(&str, &[ToolId])] = &[
    (
        "编码转换",
        &[
            ToolId::Base64,
            ToolId::Url,
            ToolId::Hex,
            ToolId::Unicode,
            ToolId::Ascii,
            ToolId::Radix,
            ToolId::QrCode,
        ],
    ),
    (
        "加密与解析",
        &[ToolId::Hash, ToolId::Crypto, ToolId::Jwt, ToolId::Complement],
    ),
    (
        "文本与数据",
        &[
            ToolId::Text,
            ToolId::VarName,
            ToolId::Regex,
            ToolId::Diff,
            ToolId::Json,
            ToolId::Pinyin,
        ],
    ),
    (
        "时间与计算",
        &[
            ToolId::Time,
            ToolId::Random,
            ToolId::Uuid,
            ToolId::Snowflake,
            ToolId::Unit,
            ToolId::Subnet,
            ToolId::Cron,
            ToolId::Sql,
        ],
    ),
];

const ROUTE_KEYS: &[(ToolId, &[&str])] = &[
    (ToolId::Hash, &["hash", "md5", "sha1", "sha256", "sha512", "sm3", "哈希"]),
    (ToolId::Base64, &["base64", "b64"]),
    (ToolId::Url, &["url", "urlencode", "urldecode", "url编码"]),
    (ToolId::Hex, &["hex", "十六进制"]),
    (ToolId::Unicode, &["unicode", "html", "html编码"]),
    (ToolId::Ascii, &["ascii"]),
    (ToolId::Radix, &["radix", "进制"]),
    (ToolId::QrCode, &["qrcode", "qr", "二维码"]),
    (ToolId::Crypto, &["crypto", "aes", "des", "sm4", "加密", "解密"]),
    (ToolId::Jwt, &["jwt"]),
    (ToolId::Complement, &["complement", "原码", "反码", "补码"]),
    (ToolId::Text, &["text", "文本"]),
    (ToolId::VarName, &["varname", "case", "变量", "命名"]),
    (ToolId::Regex, &["regex", "正则"]),
    (ToolId::Diff, &["diff", "对比", "差异"]),
    (ToolId::Json, &["json"]),
    (ToolId::Pinyin, &["pinyin", "拼音"]),
    (ToolId::Time, &["time", "timestamp", "时间戳", "时间"]),
    (ToolId::Random, &["random", "rand", "随机"]),
    (ToolId::Uuid, &["uuid"]),
    (ToolId::Snowflake, &["snowflake", "雪花", "雪花id", "id生成"]),
    (ToolId::Unit, &["unit", "unit", "换算", "单位"]),
    (ToolId::Subnet, &["subnet", "ip", "子网"]),
    (ToolId::Cron, &["cron", "crontab"]),
    (ToolId::Sql, &["sql"]),
];

/// 将查询拆成 (工具, 余下文本)：首个词命中关键字时切到对应工具，其余文本作为主输入。
fn route_query(q: &str) -> Option<(ToolId, &str)> {
    let q = q.trim();
    if q.is_empty() {
        return None;
    }
    let mut parts = q.splitn(2, char::is_whitespace);
    let first = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("").trim();
    let first_lower = first.to_lowercase();
    for (tool, keys) in ROUTE_KEYS {
        if keys.iter().any(|k| *k == first_lower.as_str() || *k == first) {
            return Some((*tool, rest));
        }
    }
    None
}

fn detect_content(q: &str) -> ToolId {
    let t = q.trim();
    if t.starts_with('{') || t.starts_with('[') {
        return ToolId::Json;
    }
    if t.starts_with("eyJ") && t.matches('.').count() >= 2 {
        return ToolId::Jwt;
    }
    if t.contains("Preparing:") {
        return ToolId::Sql;
    }
    if t.starts_with("http://") || t.starts_with("https://") {
        return ToolId::Url;
    }
    if (t.len() == 10 || t.len() == 13) && t.bytes().all(|b| b.is_ascii_digit()) {
        return ToolId::Time;
    }
    ToolId::Hash
}

struct DevToolboxApp {
    current: ToolId,
    dark: bool,
    hash: HashState,
    base64: Base64State,
    url: UrlState,
    hex: HexState,
    unicode: UnicodeState,
    ascii: AsciiState,
    radix: RadixState,
    qrcode: QrState,
    crypto: CryptoState,
    jwt: JwtState,
    complement: ComplementState,
    text: TextState,
    varname: VarNameState,
    regex: RegexState,
    diff: DiffState,
    json: JsonState,
    pinyin: PinyinState,
    time: TimeState,
    random: RandomState,
    uuid: UuidState,
    snowflake: SnowflakeState,
    unit: UnitState,
    subnet: SubnetState,
    cron: CronState,
    sql: SqlState,
}

impl Default for DevToolboxApp {
    fn default() -> Self {
        Self {
            current: ToolId::Hash,
            dark: false,
            hash: HashState::default(),
            base64: Base64State::default(),
            url: UrlState::default(),
            hex: HexState::default(),
            unicode: UnicodeState::default(),
            ascii: AsciiState::default(),
            radix: RadixState::new(),
            qrcode: QrState::default(),
            crypto: CryptoState::default(),
            jwt: JwtState::default(),
            complement: ComplementState::default(),
            text: TextState::default(),
            varname: VarNameState::default(),
            regex: RegexState::default(),
            diff: DiffState::default(),
            json: JsonState::default(),
            pinyin: PinyinState::default(),
            time: TimeState::default(),
            random: RandomState::default(),
            uuid: UuidState::default(),
            snowflake: SnowflakeState::default(),
            unit: UnitState::default(),
            subnet: SubnetState::new(),
            cron: CronState::new(),
            sql: SqlState::default(),
        }
    }
}

impl DevToolboxApp {
    fn tool_ref(&self) -> &dyn Tool {
        match self.current {
            ToolId::Hash => &self.hash,
            ToolId::Base64 => &self.base64,
            ToolId::Url => &self.url,
            ToolId::Hex => &self.hex,
            ToolId::Unicode => &self.unicode,
            ToolId::Ascii => &self.ascii,
            ToolId::Radix => &self.radix,
            ToolId::QrCode => &self.qrcode,
            ToolId::Crypto => &self.crypto,
            ToolId::Jwt => &self.jwt,
            ToolId::Complement => &self.complement,
            ToolId::Text => &self.text,
            ToolId::VarName => &self.varname,
            ToolId::Regex => &self.regex,
            ToolId::Diff => &self.diff,
            ToolId::Json => &self.json,
            ToolId::Pinyin => &self.pinyin,
            ToolId::Time => &self.time,
            ToolId::Random => &self.random,
            ToolId::Uuid => &self.uuid,
            ToolId::Snowflake => &self.snowflake,
            ToolId::Unit => &self.unit,
            ToolId::Subnet => &self.subnet,
            ToolId::Cron => &self.cron,
            ToolId::Sql => &self.sql,
        }
    }

    fn tool_mut(&mut self) -> &mut dyn Tool {
        match self.current {
            ToolId::Hash => &mut self.hash,
            ToolId::Base64 => &mut self.base64,
            ToolId::Url => &mut self.url,
            ToolId::Hex => &mut self.hex,
            ToolId::Unicode => &mut self.unicode,
            ToolId::Ascii => &mut self.ascii,
            ToolId::Radix => &mut self.radix,
            ToolId::QrCode => &mut self.qrcode,
            ToolId::Crypto => &mut self.crypto,
            ToolId::Jwt => &mut self.jwt,
            ToolId::Complement => &mut self.complement,
            ToolId::Text => &mut self.text,
            ToolId::VarName => &mut self.varname,
            ToolId::Regex => &mut self.regex,
            ToolId::Diff => &mut self.diff,
            ToolId::Json => &mut self.json,
            ToolId::Pinyin => &mut self.pinyin,
            ToolId::Time => &mut self.time,
            ToolId::Random => &mut self.random,
            ToolId::Uuid => &mut self.uuid,
            ToolId::Snowflake => &mut self.snowflake,
            ToolId::Unit => &mut self.unit,
            ToolId::Subnet => &mut self.subnet,
            ToolId::Cron => &mut self.cron,
            ToolId::Sql => &mut self.sql,
        }
    }

    fn apply_query(&mut self, query: &str) {
        let q = query.trim();
        if q.is_empty() {
            return;
        }
        let mut parts = q.splitn(2, char::is_whitespace);
        let first = parts.next().unwrap_or("").to_lowercase();
        let rest = parts.next().unwrap_or("").trim();
        if matches!(
            first.as_str(),
            "二维码解码" | "解码二维码" | "qrcodedecode" | "qrdecode" | "qrcode解码"
        ) {
            self.current = ToolId::QrCode;
            self.qrcode.open_decode(rest);
            return;
        }
        if let Some((tool, rest)) = route_query(q) {
            self.current = tool;
            if !rest.is_empty() {
                self.tool_mut().set_main_input(rest);
            }
        } else {
            let tool = detect_content(q);
            self.current = tool;
            self.tool_mut().set_main_input(q);
        }
    }

    fn sidebar(&self) -> PanelNode {
        let mut groups = Vec::new();
        for (title, tools) in GROUPS {
            groups.push(PanelNode::Text {
                text: (*title).to_string(),
                sm: true,
                semibold: true,
                medium: false,
                muted: true,
                mono: false,
                truncate: true,
                color: None,
                align: None,
                w: None,
                w_fill: true,
            });
            for tool in *tools {
                let active = self.current == *tool;
                let label = PanelNode::Text {
                    text: tool.name().to_string(),
                    sm: false,
                    semibold: active,
                    medium: false,
                    muted: !active,
                    mono: false,
                    truncate: true,
                    color: None,
                    align: None,
                    w: None,
                    w_fill: true,
                };
                let style = NodeStyle::default()
                    .w_fill()
                    .px(10.0)
                    .py(6.0)
                    .gap(6.0)
                    .items_center()
                    .rounded("md")
                    .bg(if active { "selected" } else { "background" })
                    .hover_bg("hover_row");
                groups.push(clickable_row(
                    style,
                    "tool",
                    Some(tool.id().to_string()),
                    vec![label],
                ));
            }
        }
        col(
            NodeStyle::default()
                .w(158.0)
                .h_fill()
                .px(10.0)
                .py(10.0)
                .gap(4.0)
                .bg("surface"),
            vec![
                col(
                    NodeStyle::default().w_fill().px(4.0).py(2.0).gap(2.0),
                    vec![
                        PanelNode::Text {
                            text: "DevBox 开发工具箱".to_string(),
                            sm: false,
                            semibold: true,
                            medium: false,
                            muted: false,
                            mono: false,
                            truncate: true,
                            color: None,
                            align: None,
                            w: None,
                            w_fill: true,
                        },
                        muted("25 个离线开发小工具"),
                    ],
                ),
                sep(),
                PanelNode::Scroll {
                    fill: true,
                    child: Box::new(col(NodeStyle::default().w_fill().gap(2.0), groups)),
                },
            ],
        )
    }
}

fn is_image_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".bmp", ".webp"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

impl WasmPanelApp for DevToolboxApp {
    fn on_enter(&mut self, query: &str, dark_mode: bool, host: &mut WasmPanelHost) {
        self.dark = dark_mode;
        self.apply_query(query);
        self.tool_mut().on_enter(host);
    }

    fn on_query_change(&mut self, query: &str, _host: &mut WasmPanelHost) {
        self.apply_query(query);
    }

    fn on_theme_change(&mut self, dark_mode: bool, _host: &mut WasmPanelHost) {
        self.dark = dark_mode;
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "copy" => {
                if let Some(val) = value {
                    host.copy_text(val);
                    host.toast("已复制到剪贴板");
                }
            }
            "tool" => {
                if let Some(tool) = value.and_then(ToolId::from_id) {
                    self.current = tool;
                    self.tool_mut().on_enter(host);
                }
            }
            _ => self.tool_mut().on_action(id, value, host),
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, host: &mut WasmPanelHost) -> bool {
        self.tool_mut().on_input_change(id, value, host)
    }

    fn on_tick(&mut self, host: &mut WasmPanelHost) -> bool {
        self.tool_mut().on_tick(host)
    }

    fn on_drop_files(&mut self, paths: &[String], host: &mut WasmPanelHost) {
        if self.current != ToolId::QrCode && paths.iter().any(|p| is_image_path(p)) {
            self.current = ToolId::QrCode;
        }
        self.tool_mut().on_drop_files(paths, host);
    }

    fn view(&self) -> PanelView {
        let tool = self.tool_ref();
        let main = col(
            NodeStyle::default().fill().px(14.0).py(12.0).gap(10.0),
            vec![
                row(
                    NodeStyle::default().w_fill().gap(8.0).items_center(),
                    vec![
                        PanelNode::Text {
                            text: self.current.name().to_string(),
                            sm: false,
                            semibold: true,
                            medium: false,
                            muted: false,
                            mono: false,
                            truncate: false,
                            color: None,
                            align: None,
                            w: None,
                            w_fill: false,
                        },
                        muted(self.current.desc()),
                        spacer(),
                        PanelNode::Badge {
                            text: "离线 · WASM".to_string(),
                            variant: BadgeVariant::Success,
                            close_action: None,
                        },
                    ],
                ),
                sep(),
                tool.view(),
            ],
        );
        PanelView {
            uses_sub_input: false,
            sub_input_placeholder: String::new(),
            preferred_height: Some(640.0),
            capture_keys: Vec::new(),
            refresh_ms: if self.current == ToolId::Time {
                Some(1000)
            } else {
                None
            },
            root: row(
                NodeStyle::default().fill(),
                vec![
                    self.sidebar(),
                    PanelNode::Separator { vertical: true },
                    main,
                ],
            ),
        }
    }
}

export_wasm_panel_plugin!(DevToolboxApp);
