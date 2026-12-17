# Windows 发布与更新

## 更新流程

1. 将首次安装包或便携 ZIP 发给同事。0.2.x 及以下需手动升级到 0.3.0 或更高版本。
2. 将发布目录中的 latest.json 和对应原文件名的 Portable.zip 放进员工只读的内网共享目录。先放 ZIP，最后替换清单。不要解压这份 ZIP。
3. 员工点击右上角「检查更新」，选择共享目录一次。也可以由 IT 在程序旁预置 UTF-8 格式的 updates.path，写入一行更新目录绝对路径。
4. 软件在启动时以及点击「检查更新」时读取清单。只接受签名有效且高于当前版本的稳定版。包就绪时点击「立即重启并安装」，或正常退出并重新打开。未完成的模型下载和历史会话保存在原目录。
5. 未设置目录时不会自动连接外部网站。推送代码和创建 Git 标签不会自动更改在用客户端。需要将经过验证的发布文件放入共享目录。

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

可用 PowerShell 7 运行 `./packaging/benchmark.ps1 -From 0.3.3`。在独立临时目录解压两版便携包，测量首次解压、重开、本机不存在的共享目录及旧版安装新包四种情况。脚本只对带有测试标记的临时副本启用自动退出，不接触用户安装目录。外部计时起点是脚本发起进程启动，环境变量传入时间戳。自动更新场景包含旧进程解包和重启耗时。首次解压不等于操作系统冷启动。测量结束后可清理本次脚本输出的临时目录。

## 签名与发布

签名采用 ECDSA P-256 和 SHA-256，覆盖产品、平台、版本、字节数及 ZIP 哈希。客户端内置 src-tauri/update.pub。发布私钥由 Windows DPAPI 绑定到创建它的 Windows 用户，存放在 %LOCALAPPDATA%\DocLens-Release\signing-p256.dpapi。维护者应妥善保全该用户的密钥及恢复环境。只复制加密文件到另一台电脑不足以恢复签名能力。不要提交私钥或将其随安装包分发。

签名脚本的 -Initialize 参数仅供全新发行渠道首次建钥。现有公钥或密钥存在时会拒绝覆盖。密钥不可恢复时，旧客户端无法验证新公钥签发的版本，需要通过可信渠道手动升级一次。

更新只替换程序文件。切换文件失败时尝试回退，异常断电或磁盘损坏时请从可信安装包修复。应用内更新不替换 WebView2、系统快捷方式或卸载程序。安装包本身不包含 Windows Authenticode 发布者签名。
