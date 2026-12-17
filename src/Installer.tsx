import { useState, useEffect } from "react";
import guide from "../packaging/公司内网部署说明.txt?raw";
import { invoke } from "@tauri-apps/api/core";
import { Download, FolderOpen, LoaderCircle, CheckCircle2 } from "lucide-react";

const sources = {
  gitcode: "GitCode AI",
  atomgit: "AtomGit",
  modelscope: "魔搭 ModelScope",
  huggingface: "Hugging Face",
};
type Source = keyof typeof sources;
type Progress = [number, number, boolean, boolean, Source | null];
export function Installer({ refresh }: { refresh: () => void }) {
  const [[n, total, active, checking, current], update] = useState<Progress>([
    0,
    20542732576,
    false,
    false,
    null,
  ]);
  const [source, select] = useState<Source>("gitcode");
  const [lanes, setLanes] = useState(4);
  const isLfs = source === "gitcode" || source === "atomgit";
  const [testing, test] = useState(false);
  const [pending, setPending] = useState(false);
  const [ok, passed] = useState(false);
  const [err, setError] = useState("");
  const [diagnosis, report] = useState("");
  const [copied, mark] = useState(false);
  const [manual, showManual] = useState(false);
  function reset() {
    report("");
    setError("");
    mark(false);
    showManual(false);
  }
  function failed(e: unknown, local = false) {
    const reason = String(e);
    setError(reason);
    if (!local && reason.includes("HTTP ") && reason.includes(" · ")) {
      report(
        [
          "DocLens 0.4.2",
          new Date().toISOString(),
          sources[source],
          reason,
        ].join("\n"),
      );
    }
  }
  const offline = /HTTP (401|403|407|451)\b/.test(err) && !!diagnosis;
  const details = diagnosis + "\n\n" + guide;
  async function copyInfo() {
    try {
      await navigator.clipboard.writeText(details);
      mark(true);
    } catch {
      showManual(true);
    }
  }
  useEffect(() => {
    let mounted = true;
    const poll = () =>
      invoke<Progress>("model_progress")
        .then((v) => {
          if (!mounted) return;
          update(v);
          if (v[2] && v[4]) select(v[4]);
        })
        .catch((e) => {
          if (mounted) setError(String(e));
        });
    poll();
    const id = setInterval(poll, 700);
    return () => {
      mounted = false;
      clearInterval(id);
    };
  }, []);
  async function check() {
    test(true);
    passed(false);
    reset();
    try {
      await invoke("test_source", { source });
      passed(true);
    } catch (e) {
      failed(e);
    } finally {
      test(false);
    }
  }
  async function start(local: boolean) {
    reset();
    passed(false);
    setPending(true);
    try {
      await invoke("install_model", {
        local,
        source,
        lanes: !local && isLfs ? lanes : 1,
      });
      refresh();
    } catch (e) {
      failed(e, local);
    } finally {
      setPending(false);
      invoke<Progress>("model_progress")
        .then(update)
        .catch((e) => setError(String(e)));
    }
  }
  const busy = active || testing || pending;
  const label = checking
    ? "正在校验 SHA-256"
    : active
      ? current
        ? "下载中"
        : "正在导入"
      : n === total
        ? "待校验"
        : n
          ? "可续传"
          : "未下载";
  return (
    <>
      <label htmlFor="model-source" className="text-sm font-medium">
        模型下载源
      </label>
      <div className="row mb-2">
        <select
          id="model-source"
          value={source}
          disabled={busy}
          onChange={(e) => {
            select(e.target.value as Source);
            passed(false);
            reset();
          }}
        >
          <option value="gitcode">GitCode AI（推荐）</option>
          <option value="atomgit">AtomGit（与 GitCode 共用下载节点）</option>
          <option value="modelscope">魔搭 ModelScope</option>
          <option value="huggingface">Hugging Face（原站）</option>
        </select>
        <button
          className="bordered"
          disabled={busy}
          onClick={check}
          data-testid="test-source"
        >
          {testing && <LoaderCircle className="spin" />}
          {testing ? "测试中" : "测试连接"}
        </button>
      </div>
      {isLfs && !active && (
        <fieldset className="row mb-3 text-sm" aria-label="下载连接数">
          <span>下载连接</span>
          {[4, 1].map((num) => (
            <button
              type="button"
              className="bordered"
              key={num}
              aria-pressed={lanes === num}
              disabled={busy}
              style={
                lanes === num
                  ? {
                      color: "var(--green)",
                      borderColor: "var(--green)",
                      background: "var(--soft)",
                    }
                  : {}
              }
              onClick={() => setLanes(num)}
            >
              {num === 4 ? "4 路并行" : "单连接"}
            </button>
          ))}
        </fieldset>
      )}
      <div className="text-sm mb-4 text-slate-600" aria-live="polite">
        {ok ? (
          <span className="flex items-center gap-1 text-emerald-700">
            <CheckCircle2 />
            已读到模型首尾分段。实际下载还需允许大文件。
          </span>
        ) : isLfs ? (
          "通过 " +
          sources[source] +
          " 获取 GGUF，使用 GitCode 下载节点，无需安装 Git。"
        ) : source === "modelscope" ? (
          "仅连接魔搭及其下载节点，文档留在本机。"
        ) : (
          "将连接 Hugging Face 及其下载节点，文档留在本机。"
        )}
      </div>
      <progress max={total} value={n} aria-label="模型安装进度" />
      <small>
        {label} · {(n / 1e9).toFixed(2)} / 20.54 GB
      </small>
      <div className="flex items-center gap-2 my-4">
        {active ? (
          <button
            className="bordered"
            onClick={() =>
              invoke("pause_download").catch((e) => setError(String(e)))
            }
          >
            暂停
          </button>
        ) : (
          <>
            <button
              className={offline ? "bordered" : "primary"}
              disabled={busy}
              onClick={() => start(false)}
            >
              <Download />
              {n === total ? "校验并安装" : n ? "继续下载" : "下载并安装"}
            </button>
            <button
              className={offline ? "primary" : ""}
              disabled={busy}
              onClick={() => start(true)}
            >
              <FolderOpen />
              导入 GGUF
            </button>
          </>
        )}
      </div>
      {err && (
        <div className="error mb-3 flex-col items-start" role="alert">
          <span className="break-all">{err}</span>
          {diagnosis && (
            <button
              className="bordered"
              data-testid="copy-it"
              onClick={copyInfo}
            >
              {copied ? "已复制，可发给 IT" : "复制诊断和部署说明给 IT"}
            </button>
          )}
          {manual && (
            <textarea
              readOnly
              aria-label="手动复制诊断"
              onFocus={(e) => e.target.select()}
              className="w-full"
              value={details}
            />
          )}
        </div>
      )}
      <div className="mb-2 text-sm">
        请预留 21 GB 空间。可从内网导入 GGUF，安装前校验 SHA-256。文档留在本机。
      </div>
    </>
  );
}
