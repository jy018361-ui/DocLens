# Windows 发布与更新

## 正式版发布

1. 同步 `src-tauri/Cargo.toml`、`src-tauri/Cargo.lock`、`src-tauri/tauri.conf.json` 及随包说明的版本号，完成测试后推到 main。
2. 在 main 上创建并推送对应的稳定版标签，例如 `git tag -a v0.4.1 -m "DocLens 0.4.1"` 和 `git push origin refs/tags/v0.4.1`。单独推送 main 或手动运行工作流只用于准备代码或验证构建，不创建正式版。
3. [GitHub Actions](.github/workflows/release.yml) 在 Windows 上按锁文件构建，执行模拟会话、OCR、全表计算和打包一致性测试。基础运行库和离线 WebView2 从 v0.4.0 安装包校验 SHA-256 后解压，更新运行库时同步维护 [ci-deps.ps1](packaging/ci-deps.ps1) 与第三方说明。请保留该安装包。
4. 独立发布任务只在标签触发时运行。签名步骤从 Actions Secret `DOCLENS_CI_P256` 获取专用 PKCS#8 密钥的 Base64 值，核对 `src-tauri/update-ci.pub` 后签发清单。通过真实程序替换和回滚测试，再上传草稿、核验四个附件的大小及 SHA-256，最后标记为最新正式版。若草稿验证失败，检查该草稿和日志，修正后用新版本发布。禁止覆盖已发布的版本。
5. 版本标签和可写工作流只应由受信任的维护者管理。不要向外部拉取请求提供发布密钥。下载公开发行包无需令牌。客户端从 [最新清单](https://github.com/jy018361-ui/DocLens/releases/latest/download/latest.json) 获取版本，验证签名后固定使用该版本标签的 ZIP，限制 HTTPS 重定向域名、超时和大小。程序在重启时再次验证清单及 ZIP。

## 旧版本与离线环境

0.4.0 及以前只认识本机旧公钥和文件夹更新。首次升级请从公开发行页手动安装，或在原签名机上将 GitHub 正式版便携 ZIP 及 latest.json 放入发布目录，运行 `./packaging/bridge.ps1`，验签后单独签发旧密钥清单。过渡清单和同名 ZIP 放入单独的本地或共享更新目录，保留 GitHub 发行清单原样。0.4.1 起同时支持原本地公钥与独立 CI 公钥。

新装默认 GitHub。保留原有 updates.path 配置。内容为 github 时使用 GitHub，空文件关闭自动更新，绝对路径对应离线目录。离线分发先复制完整 ZIP，再替换 latest.json。软件启动及点击「检查更新」均可拉取新版本，资料、模型和提示词不会随更新上传。

## 本地依赖

- 将已验收便携包中的 assets、llama 分别放入项目的 assets、assets/llama。资源版本见 [第三方说明](packaging/notices/README.txt)。
- 计算引擎使用 [DuckDB CLI v2.0.1 Windows amd64](https://github.com/duckdb/duckdb/releases/download/v2.0.1/duckdb-cli-windows-amd64.zip)。下载 ZIP 的 SHA-256 为 `9df372514a06e9edbdca294cc43fdfbfc4e80799c8292d0964239cfcbb8718cf`。解压到 `assets/duckdb.exe`，正式打包会再核对可执行文件的 SHA-256。升级版本需同步更新白名单、许可证并重跑全表测试。
- 准备自制演示文件 assets/sample.png 和两页的 assets/sample.pdf，每页均包含合同、备注和金额 12800。完整格式测试可安装 PyMuPDF、python-docx、python-pptx、openpyxl、Pillow 后运行 python packaging/fixtures.py。请只使用模拟资料。
- 准备 MSVC x64 可再发行库、打包脚本指定的 ONNX Runtime 许可证、Tauri NSIS 和经过微软签名的 WebView2 x64 离线安装程序。具体目录见 [打包脚本](packaging/package.ps1)。
- 运行 npm ci，再使用 PowerShell 7 执行下方命令。

```powershell
./打包.ps1 -Setup
```

脚本会构建前后端，生成便携包、安装程序、签名清单和校验值，并在独立目录验收。正式发布请同步 src-tauri/Cargo.toml 与 src-tauri/tauri.conf.json 版本，更新 Cargo.lock 及随包说明，确保版本逐次递增。

可用 PowerShell 7 运行 `./packaging/benchmark.ps1 -From 0.4.0 -Feed 发布/旧版过渡更新-0.4.1`。在独立临时目录解压两版便携包，测量首次解压、重开、本机不存在的共享目录及旧版安装新包四种情况。脚本只对带有测试标记的临时副本启用自动退出，不接触用户安装目录。外部计时起点是脚本发起进程启动，环境变量传入时间戳。自动更新场景包含旧进程解包和重启耗时。首次解压不等于操作系统冷启动。测量结束后可清理本次脚本输出的临时目录。

## 签名与发布

签名采用 ECDSA P-256 和 SHA-256，覆盖产品、平台、版本、字节数及 ZIP 哈希。客户端内置 src-tauri/update.pub。本地备用签名私钥由 Windows DPAPI 绑定到创建它的 Windows 用户，存放在 %LOCALAPPDATA%\DocLens-Release\signing-p256.dpapi。维护者应妥善保全该用户的密钥及恢复环境。只复制加密文件到另一台电脑不足以恢复签名能力。不要提交私钥或将其随安装包分发。

签名脚本的 -Initialize 参数仅供全新发行渠道首次建钥。现有公钥或密钥存在时会拒绝覆盖。密钥不可恢复时，旧客户端无法验证新公钥签发的版本，需要通过可信渠道手动升级一次。

更新只替换程序文件。切换文件失败时尝试回退，异常断电或磁盘损坏时请从可信安装包修复。应用内更新不替换 WebView2、系统快捷方式或卸载程序。安装包本身不包含 Windows Authenticode 发布者签名。
