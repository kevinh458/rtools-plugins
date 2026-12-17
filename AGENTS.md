# RTools Plugins 仓库开发与发版规则

## 版本迭代规范

- **每个插件每次更新默认只迭代一个小版本（Patch +1）**：例如 `1.0.0` → `1.0.1` → `1.0.2`。
- 除非用户明确要求升级次版本（minor）或主版本（major），否则不要跳过小版本号。
- 修改插件代码后，同步递增对应插件目录下 `plugin.json`（与 `Cargo.toml`）的版本号，推送到 `main` 后由 GitHub Actions 自动构建发布并更新 `registry.json`。
- 每个插件都应具备清晰可辨识的图标（在插件目录提供 `logo.png` 或在 `plugin.json` 中声明 `icon`）。
