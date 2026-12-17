import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { RefreshCw, FolderOpen, ArrowUpCircle, X } from "lucide-react";
type Info = {
  version: string;
  source: string;
  message: string;
  ready: boolean;
};
export function Updates({ busy }: { busy: boolean }) {
  const [info, set] = useState<Info>({
    version: "",
    source: "",
    message: "",
    ready: false,
  });
  const [visible, open] = useState(false),
    [working, run] = useState(false),
    [error, warn] = useState("");
  const [diagnostics, report] = useState("");
  async function update(action: string) {
    if (working) return;
    run(true);
    warn("");
    try {
      set(await invoke<Info>("software_update", { action }));
    } catch (e) {
      warn(String(e));
      try {
        set(await invoke<Info>("software_update", { action: "status" }));
      } catch {}
    } finally {
      run(false);
    }
  }
  useEffect(() => {
    void update("startup");
  }, []);
  useEffect(() => {
    if (!visible) return;
    const close = (e: KeyboardEvent) => {
      if (e.key === "Escape") open(false);
    };
    window.addEventListener("keydown", close);
    return () => window.removeEventListener("keydown", close);
  }, [visible]);
  return (
    <>
      <button
        className={info.ready ? "bordered green" : "bordered"}
        title="检查更新"
        onClick={() => {
          open(true);
          if (info.source && !working && !info.ready) void update("check");
        }}
      >
        {working ? <RefreshCw className="spin" /> : <ArrowUpCircle />}
        {info.ready ? "重启更新" : "检查更新"}
      </button>
      {visible && (
        <div
          className="shade"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) open(false);
          }}
        >
          <div
            className="dialog"
            role="dialog"
            aria-label="软件更新"
            aria-modal="true"
          >
            <button title="关闭" className="close" onClick={() => open(false)}>
              <X />
            </button>
            <h2>软件更新</h2>
            <button
              onClick={async () => {
                try {
                  const v = await invoke<{
                    version: string;
                    stages: [string, number][];
                    before?: number;
                  }>("startup_times", { stage: "read" });
                  const s = [
                    "DocLens " + v.version,
                    v.before != null
                      ? "外部启动至入口 " + v.before + " ms"
                      : "以下从进程入口计时",
                    ...v.stages.map(([k, n]) => k + " " + n + " ms"),
                  ].join("\n");
                  report(s);
                  await navigator.clipboard.writeText(s);
                } catch {
                  warn("无法复制，请手动选择时间线");
                }
              }}
            >
              复制启动诊断
            </button>
            {diagnostics && <pre className="text-xs">{diagnostics}</pre>}
            <p>当前版本　DocLens {info.version || "…"}</p>
            <div className="rounded-lg bg-teal-50 p-3 break-all">
              <b>
                {!info.source ? "首次使用，请选择更新目录" : "自动更新目录"}
              </b>
              {info.source && <div>{info.source}</div>}
            </div>
            <p className="text-sm">
              选择 IT
              提供的共享目录后，每次启动会自动检查并下载新版。签名校验通过后，下次打开时安装。保留本地模型、资料和历史会话。
            </p>
            <div className="row flex-wrap">
              {info.ready ? (
                <button
                  className="primary"
                  disabled={working || busy}
                  onClick={() => update("restart")}
                >
                  {busy ? "请先完成当前任务或保存输入" : "立即重启并安装"}
                </button>
              ) : (
                <button
                  className="primary"
                  disabled={working}
                  onClick={() => update("folder")}
                >
                  <FolderOpen />
                  {info.source ? "更换目录" : "选择目录并检查"}
                </button>
              )}
              {info.source && !info.ready && (
                <button disabled={working} onClick={() => update("check")}>
                  重新检查
                </button>
              )}
              {info.source && (
                <button
                  disabled={working || info.ready}
                  onClick={() => update("off")}
                >
                  关闭自动更新
                </button>
              )}
            </div>
            <div aria-live="polite" className="mt-3 break-all">
              {working ? (
                "正在检查并准备更新，可以先关闭此窗口…"
              ) : error ? (
                <div className="error">{error}</div>
              ) : (
                info.message
              )}
            </div>
            {(info.ready ||
              info.message.startsWith("更新失败") ||
              error.includes("待安装")) && (
              <button disabled={working} onClick={() => update("discard")}>
                清除待安装包
              </button>
            )}
          </div>
        </div>
      )}
    </>
  );
}
