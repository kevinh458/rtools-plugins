use crate::tools::Tool;
use crate::ui::*;
use crate::util::{b64_decode, b64_encode, hex_decode, hex_encode};
use aes::{Aes128, Aes192, Aes256};
use cbc::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use des::{Des, TdesEde3};
use rtools_plugin_sdk::panel::PanelNode;
use rtools_plugin_sdk::wasm::WasmPanelHost;
use sm4::Sm4;

const ALGOS: &[&str] = &[
    "AES-128-CBC",
    "AES-192-CBC",
    "AES-256-CBC",
    "DES-CBC",
    "3DES-CBC",
    "SM4-CBC",
    "RC4",
];

const ENCODINGS: &[&str] = &["Base64", "Hex"];

#[derive(Default)]
pub struct CryptoState {
    input: String,
    rev: u64,
    algo: usize,
    decrypt: bool,
    key: String,
    iv: String,
    hex_key: bool,
    out_enc: usize,
}

fn rc4_apply(key: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    if key.is_empty() {
        return Err("RC4 密钥不能为空".into());
    }
    let mut s: [u8; 256] = core::array::from_fn(|i| i as u8);
    let mut j: u8 = 0;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, j as usize);
    }
    let mut out = Vec::with_capacity(data.len());
    let (mut i, mut j) = (0u8, 0u8);
    for &b in data {
        i = i.wrapping_add(1);
        j = j.wrapping_add(s[i as usize]);
        s.swap(i as usize, j as usize);
        let k = s[(s[i as usize].wrapping_add(s[j as usize])) as usize];
        out.push(b ^ k);
    }
    Ok(out)
}

fn key_err(name: &str, need: usize, got: usize) -> String {
    format!("{name} 需要 {need} 字节密钥（当前 {got} 字节）")
}

fn aes_enc(key: &[u8], iv: &[u8], data: &[u8], algo: usize) -> Result<Vec<u8>, String> {
    if iv.len() != 16 {
        return Err(format!("AES 需要 16 字节 IV（当前 {} 字节）", iv.len()));
    }
    match algo {
        0 => {
            if key.len() != 16 {
                return Err(key_err("AES-128", 16, key.len()));
            }
            let e = cbc::Encryptor::<Aes128>::new_from_slices(key, iv).map_err(|_| "密钥或 IV 长度错误")?;
            Ok(e.encrypt_padded_vec_mut::<Pkcs7>(data))
        }
        1 => {
            if key.len() != 24 {
                return Err(key_err("AES-192", 24, key.len()));
            }
            let e = cbc::Encryptor::<Aes192>::new_from_slices(key, iv).map_err(|_| "密钥或 IV 长度错误")?;
            Ok(e.encrypt_padded_vec_mut::<Pkcs7>(data))
        }
        _ => {
            if key.len() != 32 {
                return Err(key_err("AES-256", 32, key.len()));
            }
            let e = cbc::Encryptor::<Aes256>::new_from_slices(key, iv).map_err(|_| "密钥或 IV 长度错误")?;
            Ok(e.encrypt_padded_vec_mut::<Pkcs7>(data))
        }
    }
}

fn aes_dec(key: &[u8], iv: &[u8], data: &[u8], algo: usize) -> Result<Vec<u8>, String> {
    if iv.len() != 16 {
        return Err(format!("AES 需要 16 字节 IV（当前 {} 字节）", iv.len()));
    }
    let unpad_err = |_| "解密失败：密钥/IV 错误或密文损坏".to_string();
    match algo {
        0 => {
            if key.len() != 16 {
                return Err(key_err("AES-128", 16, key.len()));
            }
            let d = cbc::Decryptor::<Aes128>::new_from_slices(key, iv).map_err(|_| "密钥或 IV 长度错误")?;
            d.decrypt_padded_vec_mut::<Pkcs7>(data).map_err(unpad_err)
        }
        1 => {
            if key.len() != 24 {
                return Err(key_err("AES-192", 24, key.len()));
            }
            let d = cbc::Decryptor::<Aes192>::new_from_slices(key, iv).map_err(|_| "密钥或 IV 长度错误")?;
            d.decrypt_padded_vec_mut::<Pkcs7>(data).map_err(unpad_err)
        }
        _ => {
            if key.len() != 32 {
                return Err(key_err("AES-256", 32, key.len()));
            }
            let d = cbc::Decryptor::<Aes256>::new_from_slices(key, iv).map_err(|_| "密钥或 IV 长度错误")?;
            d.decrypt_padded_vec_mut::<Pkcs7>(data).map_err(unpad_err)
        }
    }
}

fn des_enc(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    if key.len() != 8 {
        return Err(key_err("DES", 8, key.len()));
    }
    if iv.len() != 8 {
        return Err(format!("DES 需要 8 字节 IV（当前 {} 字节）", iv.len()));
    }
    let e = cbc::Encryptor::<Des>::new_from_slices(key, iv).map_err(|_| "密钥或 IV 长度错误")?;
    Ok(e.encrypt_padded_vec_mut::<Pkcs7>(data))
}

fn des_dec(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    if key.len() != 8 {
        return Err(key_err("DES", 8, key.len()));
    }
    if iv.len() != 8 {
        return Err(format!("DES 需要 8 字节 IV（当前 {} 字节）", iv.len()));
    }
    let d = cbc::Decryptor::<Des>::new_from_slices(key, iv).map_err(|_| "密钥或 IV 长度错误")?;
    d.decrypt_padded_vec_mut::<Pkcs7>(data)
        .map_err(|_| "解密失败：密钥/IV 错误或密文损坏".to_string())
}

fn tdes_enc(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    if key.len() != 24 {
        return Err(key_err("3DES", 24, key.len()));
    }
    if iv.len() != 8 {
        return Err(format!("3DES 需要 8 字节 IV（当前 {} 字节）", iv.len()));
    }
    let e = cbc::Encryptor::<TdesEde3>::new_from_slices(key, iv).map_err(|_| "密钥或 IV 长度错误")?;
    Ok(e.encrypt_padded_vec_mut::<Pkcs7>(data))
}

fn tdes_dec(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    if key.len() != 24 {
        return Err(key_err("3DES", 24, key.len()));
    }
    if iv.len() != 8 {
        return Err(format!("3DES 需要 8 字节 IV（当前 {} 字节）", iv.len()));
    }
    let d = cbc::Decryptor::<TdesEde3>::new_from_slices(key, iv).map_err(|_| "密钥或 IV 长度错误")?;
    d.decrypt_padded_vec_mut::<Pkcs7>(data)
        .map_err(|_| "解密失败：密钥/IV 错误或密文损坏".to_string())
}

fn sm4_enc(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    if key.len() != 16 {
        return Err(key_err("SM4", 16, key.len()));
    }
    if iv.len() != 16 {
        return Err(format!("SM4 需要 16 字节 IV（当前 {} 字节）", iv.len()));
    }
    let e = cbc::Encryptor::<Sm4>::new_from_slices(key, iv).map_err(|_| "密钥或 IV 长度错误")?;
    Ok(e.encrypt_padded_vec_mut::<Pkcs7>(data))
}

fn sm4_dec(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    if key.len() != 16 {
        return Err(key_err("SM4", 16, key.len()));
    }
    if iv.len() != 16 {
        return Err(format!("SM4 需要 16 字节 IV（当前 {} 字节）", iv.len()));
    }
    let d = cbc::Decryptor::<Sm4>::new_from_slices(key, iv).map_err(|_| "密钥或 IV 长度错误")?;
    d.decrypt_padded_vec_mut::<Pkcs7>(data)
        .map_err(|_| "解密失败：密钥/IV 错误或密文损坏".to_string())
}

impl CryptoState {
    fn compute(&self) -> Result<String, String> {
        let key = if self.hex_key {
            hex_decode(&self.key).map_err(|e| format!("密钥 Hex 解析失败: {e}"))?
        } else {
            self.key.as_bytes().to_vec()
        };
        let iv = if self.hex_key {
            hex_decode(&self.iv).unwrap_or_default()
        } else {
            self.iv.as_bytes().to_vec()
        };
        if self.decrypt {
            let cipher_bytes = if self.out_enc == 0 {
                b64_decode(&self.input)?
            } else {
                hex_decode(&self.input)?
            };
            let plain = match self.algo {
                0..=2 => aes_dec(&key, &iv, &cipher_bytes, self.algo)?,
                3 => des_dec(&key, &iv, &cipher_bytes)?,
                4 => tdes_dec(&key, &iv, &cipher_bytes)?,
                5 => sm4_dec(&key, &iv, &cipher_bytes)?,
                _ => rc4_apply(&key, &cipher_bytes)?,
            };
            Ok(String::from_utf8_lossy(&plain).into_owned())
        } else {
            let data = self.input.as_bytes();
            let out = match self.algo {
                0..=2 => aes_enc(&key, &iv, data, self.algo)?,
                3 => des_enc(&key, &iv, data)?,
                4 => tdes_enc(&key, &iv, data)?,
                5 => sm4_enc(&key, &iv, data)?,
                _ => rc4_apply(&key, data)?,
            };
            Ok(if self.out_enc == 0 {
                b64_encode(&out, false)
            } else {
                hex_encode(&out, false)
            })
        }
    }
}

impl Tool for CryptoState {
    fn set_main_input(&mut self, text: &str) -> bool {
        self.input = text.to_string();
        self.rev += 1;
        true
    }

    fn on_enter(&mut self, _host: &mut WasmPanelHost) {
        if self.key.is_empty() {
            self.key = "0123456789abcdef".to_string();
            self.iv = "0000000000000000".to_string();
            self.rev += 1;
        }
    }

    fn on_action(&mut self, id: &str, value: Option<&str>, host: &mut WasmPanelHost) {
        match id {
            "crypto_enc" => self.decrypt = false,
            "crypto_dec" => self.decrypt = true,
            "crypto_hexkey" => self.hex_key = value == Some("1"),
            "copy_output" => match self.compute() {
                Ok(out) if !out.is_empty() => {
                    host.copy_text(out);
                    host.toast("已复制结果");
                }
                Ok(_) => host.toast("结果为空"),
                Err(e) => host.toast(e),
            },
            _ => {}
        }
    }

    fn on_input_change(&mut self, id: &str, value: &str, _host: &mut WasmPanelHost) -> bool {
        match id {
            "crypto_algo" => {
                self.algo = value.parse().unwrap_or(0);
                true
            }
            "crypto_encoding" => {
                self.out_enc = value.parse().unwrap_or(0);
                true
            }
            "crypto_key" => {
                self.key = value.to_string();
                true
            }
            "crypto_iv" => {
                self.iv = value.to_string();
                true
            }
            "crypto_input" => {
                self.input = value.to_string();
                true
            }
            _ => false,
        }
    }

    fn view(&self) -> PanelNode {
        let result = self.compute();
        let (out, status) = match &result {
            Ok(s) => (
                s.clone(),
                muted(format!(
                    "{} · {} · 输出编码 {}",
                    ALGOS[self.algo.min(ALGOS.len() - 1)],
                    if self.decrypt { "解密" } else { "加密" },
                    ENCODINGS[self.out_enc.min(1)]
                )),
            ),
            Err(e) => (String::new(), error_line(format!("错误: {e}"))),
        };
        let hint = if self.algo == 6 {
            "RC4 仅需密钥（任意非空长度），不需要 IV。"
        } else {
            "密钥/IV 长度：AES-128 16/16、AES-192 24/16、AES-256 32/16、DES 8/8、3DES 24/8、SM4 16/16（字节）。"
        };
        col_fill(
            8.0,
            vec![
                flow(vec![
                    select("crypto_algo", self.algo, &strs(ALGOS), Some(130.0)),
                    tab_btn("crypto_enc", "加密", !self.decrypt),
                    tab_btn("crypto_dec", "解密", self.decrypt),
                    checkbox("crypto_hexkey", self.hex_key, "密钥/IV 为 Hex"),
                    select("crypto_encoding", self.out_enc, &strs(ENCODINGS), Some(84.0)),
                    spacer(),
                    copy_output_btn(),
                ]),
                row_wrap(vec![
                    muted("密钥"),
                    input("crypto_key", &self.key, self.rev, "密钥"),
                    muted("IV"),
                    input("crypto_iv", &self.iv, self.rev, "初始向量"),
                ]),
                muted_fill(hint),
                status,
                area(
                    "crypto_input",
                    &self.input,
                    self.rev,
                    if self.decrypt {
                        "输入密文（Base64 或 Hex，由右上角编码决定）…"
                    } else {
                        "输入要加密的明文…"
                    },
                ),
                output_area("crypto_output", out, "结果…"),
            ],
        )
    }
}

fn strs(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}
