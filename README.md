# RTools 插件仓库 (`rtools-plugins`)

本仓库用于托管 **RTools** 外部纯 Rust 动态插件（JSON-RPC 协议、空闲 0 MB 内存），并通过 GitHub Actions 实现**增量自动构建**：**改动哪个插件就只编译哪个插件**，自动发布到对应 GitHub Release，并自动回写更新 `registry.json`。

## 在 RTools 中使用

RTools 内置默认插件源已指向本仓库的 `registry.json`：

```text
https://raw.githubusercontent.com/kevinh458/rtools-plugins/main/registry.json
```

打开 RTools → 输入 `store` / `插件市场` → 自动拉取列表即可一键**安装 / 检查更新 / 一键全部更新**（国内直连超时时 RTools 会自动回退内置加速镜像，也可自行配置加速前缀）。

## 新增或更新一个插件

1. 在 `plugins/<plugin-id>/` 下创建独立目录，包含：
   - `Cargo.toml`
   - `plugin.json`（其中 `id` 与目录名保持一致，`version` 采用 SemVer 如 `1.0.0`）
   - `src/main.rs`（实现单行 stdin JSON → 单行 stdout JSON 协议）
2. 每次需要发布新版本给所有用户更新时：
   - 修改代码后，将 `plugin.json` 中的 `"version"` 递增（如 `1.0.0` → `1.0.1`）。
   - 推送到 `main` 分支，GitHub Actions 会自动检测发生变动的插件目录，仅编译该插件、计算 SHA-256、创建 Release `<id>-v<version>` 并自动更新 `registry.json`。
3. 也可在 GitHub 网页端 `Actions → Build Changed Plugins → Run workflow` 手动触发构建单个或全部插件。

## 可选：开启 Cloudflare Pages 国内免代理直连镜像

如希望插件下载完全不依赖 GitHub 加速镜像，只需在仓库 `Settings → Secrets and variables → Actions` 添加：
- Secret: `CLOUDFLARE_API_TOKEN`（具备 Cloudflare Pages Edit 权限）
- Secret: `CLOUDFLARE_ACCOUNT_ID`
- Variable（可选）: `CF_PAGES_PROJECT`（默认 `rtools-plugins`）

配置后每次构建会自动将 `registry.json` 与插件 `.exe` 同步部署到 `https://<project>.pages.dev`。
