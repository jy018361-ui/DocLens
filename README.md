# DocLens 文档助手

面向 Windows 10/11 x64 的本地文档助手。使用 Rust、Tauri 2、React 和 Rig。把 PDF、图片、Excel、Word、PPT、文本或 ZIP 拖到会话后，应用会自动提取原文，对支持的图片进行 OCR。提问时会话内的资料共享上下文。

- [使用说明](packaging/使用说明.txt)
- [公司内网部署](packaging/公司内网部署说明.txt)
- [Windows 发布与更新](UPDATES.md)

## 使用

打开完整解压的便携版，或安装含 WebView2 的安装版。本地 OCR 和原文导出可独立使用。问答需要在左下角下载或导入指定的 Qwen3.6-35B-A3B Q4_K_M GGUF。建议 32 GB 以上内存。

从 [GitHub Releases](https://github.com/jy018361-ui/DocLens/releases/latest) 获取正式版。0.4.1 起，新装程序默认在启动及点击「检查更新」时从 GitHub 获取签名清单，并自动下载更高版本的便携包。用户无需 GitHub 账号或公司服务器。原有离线目录和关闭偏好会保留，在「检查更新」中点「使用 GitHub 更新」即可切换。

0.4.0 及以前的程序需要先手动安装一次新版本，或使用维护者按旧公钥签发的过渡包。安装版请退出程序后安装到原目录。便携版请先备份，然后将解压后的程序文件覆盖到原目录，保留 data 和 models。

## 0.4.0 全表核对

带表格的会话可以直接提问，例如「按付款主体、供应商编号、币种和金额，找出 7 个自然日内至少三笔的重复付款候选」。也可以用「字段设置」直接指定规则。完整结果有独立的版本、分组金额、例外和原始行关系，点击结果行号可回查。请在执行记录里检查本轮实际覆盖范围。原文引用命中只说明存在对应文字。

Rust 校验 Rig 提出的字段与条件，计算由按需启动的本地 DuckDB 进程执行。模型没有自由 SQL、文件路径或系统命令接口。计算结果使用单独的 `data/audits.sqlite`。导出全部明细按完整结果写入工作簿，保存前核验行数及单元格内容。详情和适用范围见[版本计划与验收](ROADMAP.md)。

## 推理设置

在模型面板切换流式预览、N-gram 推测解码和性能核调度。默认开启流式输出，保留普通解码与 Windows 系统调度。推测解码使用现有模型，不另下载草稿模型。选择性能核后建议再跑一次测速，两种调度各自保存测试结果。可展开回答下方的「本轮用时」查看首段文字、整轮耗时和推测候选采纳情况。

## 开发

推荐在 Windows x64 使用 PowerShell 7、Node 22、Rust stable MSVC、Visual Studio C++ Build Tools、Windows SDK 与 WebView2。

```powershell
npm ci
npm run build
node packaging/smoke.cjs
cargo build --locked --release --manifest-path src-tauri/Cargo.toml
cargo test --locked --release --manifest-path src-tauri/Cargo.toml update::
```

仓库保存源码、锁文件、更新公钥、构建和测试脚本以及一张合成 OCR 样图。模型、业务文档、DLL、凭据、签名私钥、缓存及安装文件不进 Git。需要运行 OCR 和完整回归时，按发布说明准备本地依赖。请勿将处理过业务资料的运行目录作为分发包。
