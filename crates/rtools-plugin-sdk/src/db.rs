use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DbDoc {
    #[serde(rename = "_id")]
    pub id: String,
    #[serde(rename = "_rev")]
    pub rev: String,
    pub updated_at: i64,
    #[serde(rename = "_deleted", default, skip_serializing_if = "is_false")]
    pub deleted: bool,
    pub data: Value,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbPutResult {
    pub id: String,
    pub ok: bool,
    pub rev: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct NamespaceFile {
    schema_version: u32,
    namespace: String,
    docs: BTreeMap<String, DbDoc>,
}

static DB_CACHE: OnceLock<Mutex<BTreeMap<String, NamespaceFile>>> = OnceLock::new();

fn db_cache() -> &'static Mutex<BTreeMap<String, NamespaceFile>> {
    DB_CACHE.get_or_init(|| Mutex::new(BTreeMap::new()))
}

pub fn db_root_dir() -> PathBuf {
    let dir = crate::data_dir().join("db");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn plugin_local_data_dir(namespace: &str) -> PathBuf {
    let safe = sanitize_namespace(namespace);
    let dir = crate::data_dir().join("local_data").join(safe);
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[derive(Debug, Clone)]
pub struct PluginDb {
    namespace: String,
}

impl PluginDb {
    pub fn new(namespace: impl Into<String>) -> Self {
        Self {
            namespace: sanitize_namespace(&namespace.into()),
        }
    }

    pub fn local_data_dir(&self) -> PathBuf {
        plugin_local_data_dir(&self.namespace)
    }

    pub fn put(&self, id: &str, data: Value, expected_rev: Option<&str>) -> DbPutResult {
        let id = id.trim();
        if id.is_empty() {
            return DbPutResult {
                id: String::new(),
                ok: false,
                rev: None,
                error: Some("Document _id cannot be empty".to_string()),
            };
        }
        let Ok(mut cache) = db_cache().lock() else {
            return DbPutResult {
                id: id.to_string(),
                ok: false,
                rev: None,
                error: Some("DB lock poisoned".to_string()),
            };
        };
        let ns = load_namespace_locked(&mut cache, &self.namespace);

        let next_seq = if let Some(existing) = ns.docs.get(id) {
            if let Some(exp) = expected_rev
                && !existing.deleted
                && existing.rev != exp
            {
                return DbPutResult {
                    id: id.to_string(),
                    ok: false,
                    rev: Some(existing.rev.clone()),
                    error: Some(format!(
                        "Document update conflict: expected rev {exp}, current {}",
                        existing.rev
                    )),
                };
            }
            parse_rev_seq(&existing.rev) + 1
        } else {
            1
        };

        let now = now_ms();
        let rev = make_rev(next_seq, id, &data, false);
        let doc = DbDoc {
            id: id.to_string(),
            rev: rev.clone(),
            updated_at: now,
            deleted: false,
            data,
        };
        ns.docs.insert(id.to_string(), doc);
        match persist_namespace(ns) {
            Ok(()) => DbPutResult {
                id: id.to_string(),
                ok: true,
                rev: Some(rev),
                error: None,
            },
            Err(e) => DbPutResult {
                id: id.to_string(),
                ok: false,
                rev: None,
                error: Some(e),
            },
        }
    }

    pub fn get(&self, id: &str) -> Option<DbDoc> {
        let mut cache = db_cache().lock().ok()?;
        let ns = load_namespace_locked(&mut cache, &self.namespace);
        ns.docs.get(id).filter(|d| !d.deleted).cloned()
    }

    pub fn set_item<T: Serialize>(&self, key: &str, value: &T) -> Result<(), String> {
        let val = serde_json::to_value(value).map_err(|e| e.to_string())?;
        let res = self.put(key, val, None);
        if res.ok {
            Ok(())
        } else {
            Err(res.error.unwrap_or_else(|| "写入 dbStorage 失败".to_string()))
        }
    }

    pub fn get_item<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let doc = self.get(key)?;
        serde_json::from_value(doc.data).ok()
    }

    pub fn load_or_migrate<T: DeserializeOwned + Serialize + Default>(
        &self,
        key: &str,
        legacy_file: &str,
    ) -> T {
        if let Some(val) = self.get_item::<T>(key) {
            return val;
        }
        let legacy_path = crate::data_dir().join(legacy_file);
        if legacy_path.exists()
            && let Ok(raw) = std::fs::read_to_string(&legacy_path)
            && let Ok(parsed) = serde_json::from_str::<T>(&raw)
        {
            let _ = self.set_item(key, &parsed);
            return parsed;
        }
        T::default()
    }
}

fn load_namespace_locked<'a>(
    cache: &'a mut BTreeMap<String, NamespaceFile>,
    namespace: &str,
) -> &'a mut NamespaceFile {
    let key = sanitize_namespace(namespace);
    if !cache.contains_key(&key) {
        let path = db_root_dir().join(format!("{key}.json"));
        let loaded = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<NamespaceFile>(&s).ok())
            .unwrap_or_else(|| NamespaceFile {
                schema_version: 1,
                namespace: key.clone(),
                docs: BTreeMap::new(),
            });
        cache.insert(key.clone(), loaded);
    }
    cache.get_mut(&key).expect("just inserted")
}

fn persist_namespace(ns: &NamespaceFile) -> Result<(), String> {
    let path = db_root_dir().join(format!("{}.json", ns.namespace));
    let tmp = db_root_dir().join(format!("{}.json.tmp", ns.namespace));
    let content = serde_json::to_string_pretty(ns).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, content).map_err(|e| format!("写入数据库临时文件失败: {e}"))?;
    std::fs::rename(&tmp, &path)
        .or_else(|_| {
            let _ = std::fs::remove_file(&path);
            std::fs::rename(&tmp, &path)
        })
        .map_err(|e| format!("提交数据库文件失败: {e}"))
}

fn sanitize_namespace(raw: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() {
        "default".to_string()
    } else {
        s
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn parse_rev_seq(rev: &str) -> u64 {
    rev.split('-')
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0)
}

fn make_rev(seq: u64, id: &str, data: &Value, deleted: bool) -> String {
    let mut hasher = Sha256::new();
    hasher.update(id.as_bytes());
    hasher.update(b":");
    hasher.update(if deleted { b"1" } else { b"0" });
    hasher.update(b":");
    hasher.update(data.to_string().as_bytes());
    let digest = format!("{:x}", hasher.finalize());
    format!("{seq}-{}", &digest[..12])
}
