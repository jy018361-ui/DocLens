import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
type Score = { threads: number; prompt: number; generation: number };
export type Perf = {
  loaded: boolean;
  preload_s?: number | null;
  fast_threads: number;
  options: {
    window: "64K" | "128K" | "256K";
    q8: boolean;
    residency: "smart" | "always" | "timed";
    skip_warmup: boolean;
    stream: boolean;
    ngram: boolean;
    performance: boolean;
  };
  profile: {
    warm: boolean;
    prompt: number;
    generation: number;
    scores: Score[];
    ubatch: number;
    batches: { size: number; prompt: number }[];
  };
};
export type Stats = {
  window?: number;
  input?: number | null;
  cached?: number | null;
  count_hits?: number;
  focused?: boolean;
  q8?: boolean;
  recent?: number;
  earlier?: number;
  omitted?: number;
  pinned?: boolean;
  elapsed: number;
  compact?: boolean;
  source_chars?: number;
  skip_warmup?: boolean;
  first_s?: number;
  stream?: boolean;
  performance?: boolean;
  ngram?: boolean;
  fallback?: boolean;
  output_tokens: number | null;
  load_s: number;
  warm: boolean;
  threads: number;
  batch: number;
  ubatch?: number;
  segments?: number;
  summaries?: number;
  reused?: number;
  rates: null | {
    prompt_s: number;
    generation_s: number;
    prompt_tokens: number;
    generation_tokens: number;
    draft?: number | null;
    accepted?: number | null;
  };
};
const speed = (tokens: number, s: number) =>
  s > 0 ? (tokens / s).toFixed(1) + " token/s" : "—";
export function Times({ stats: s }: { stats: Stats }) {
  const r = s.rates;
  return (
    <details className="text-xs text-slate-500 my-3 leading-6">
      <summary className="cursor-pointer">
        本轮用时 {s.elapsed.toFixed(1)} 秒　
        {s.output_tokens
          ? "整轮 " + speed(s.output_tokens, s.elapsed) + "　"
          : ""}
        {s.first_s !== undefined && <>首段文字 {s.first_s.toFixed(1)} 秒　</>}
        {s.warm ? "已复用模型" : "加载 " + s.load_s.toFixed(1) + " 秒"}
        {r ? "　生成 " + speed(r.generation_tokens, r.generation_s) : ""}
      </summary>
      {s.output_tokens && (
        <div>
          最终回答 {s.output_tokens} token · 整轮速度按最终回答除以总用时计算
        </div>
      )}
      {s.stream !== undefined && (
        <div>
          {s.stream ? "流式输出" : "完整输出"} ·{" "}
          {s.performance ? "仅性能核" : "系统调度"} ·{" "}
          {s.fallback
            ? "启动失败，已回退普通解码"
            : s.ngram
              ? "已请求 N-gram 推测解码"
              : "普通解码"}
        </div>
      )}
      {s.window && (
        <div className="my-2 rounded-lg bg-slate-50 p-3">
          <div className="flex justify-between">
            <b>
              上下文 {s.input != null ? s.input.toLocaleString() + " / " : ""}
              {s.window / 1024}K
            </b>
            <span>{s.q8 ? "Q8" : "FP16"} 缓存</span>
          </div>
          {s.input != null && (
            <progress
              aria-label="最后一次模型请求的输入占用"
              max={s.window}
              value={s.input}
              style={{ width: "100%" }}
            />
          )}
          <div>
            {s.input != null
              ? "最后一次请求的输入量"
              : "未取得最后一次请求的输入量"}
            {s.cached != null && (
              <> · 前缀复用 {s.cached.toLocaleString()} token</>
            )}
            {!!s.count_hits && <> · 复用 {s.count_hits} 段分词计数</>}
          </div>
          <div>
            完整对话 {s.recent} 轮 · 历史摘录 {s.earlier} 轮
            {!!s.omitted && <> · 另有 {s.omitted} 轮未带入</>}
            {s.pinned && " · 已应用固定口径"}
          </div>
        </div>
      )}
      {s.compact !== undefined && (
        <div>
          {s.compact
            ? "短文直读 · 发送完整原文，省去工具说明"
            : s.focused
              ? "关键词定位"
              : "工具模式"}{" "}
          · 原文 {s.source_chars} 字符
          {!s.warm &&
            s.skip_warmup !== undefined &&
            (s.skip_warmup ? " · 已跳过启动预热" : " · 启动时预热")}
        </div>
      )}
      {s.segments !== undefined && (
        <div>
          资料 {s.segments} 段 · 中间摘要 {s.summaries} 份，其中复用 {s.reused}{" "}
          份{s.ubatch && <> · 读入批量 {s.ubatch}</>}
        </div>
      )}
      {r ? (
        <div>
          <div>
            读入 {r.prompt_tokens} token · {r.prompt_s.toFixed(1)} 秒 ·{" "}
            {speed(r.prompt_tokens, r.prompt_s)} · {s.batch} 线程
          </div>
          <div>
            生成 {r.generation_tokens} token · {r.generation_s.toFixed(1)} 秒 ·{" "}
            {speed(r.generation_tokens, r.generation_s)} · {s.threads} 线程
          </div>
          {s.ngram && r.draft != null && r.accepted != null && (
            <div>
              {r.draft === 0
                ? "本轮未产生推测候选，按普通方式生成。"
                : `推测候选 ${r.draft} token · 采纳 ${r.accepted} token（${((100 * r.accepted) / r.draft).toFixed(1)}%）`}
            </div>
          )}
          <div>
            读入量含提示词、原文、历史和可能的工具调用。整轮从发送算起，提前加载的时间另计。
          </div>
        </div>
      ) : (
        <div>此轮未取得完整的引擎分项计数。</div>
      )}
    </details>
  );
}
export function Speed({
  busy,
  tune,
}: {
  busy: boolean;
  tune: (mode: "tune" | "batch" | "preload") => Promise<Perf>;
}) {
  const [info, set] = useState<Perf>(),
    [error, warn] = useState(""),
    [action, enter] = useState("");
  async function run(a: string, value?: string) {
    enter(a);
    warn("");
    try {
      set(
        a === "tune" || a === "batch" || a === "preload"
          ? await tune(a)
          : await invoke<Perf>("performance", {
              action: a,
              ...((a === "window" || a === "residency") && { [a]: value }),
            }),
      );
    } catch (e) {
      warn(String(e));
    } finally {
      enter("");
    }
  }
  useEffect(() => {
    void run("status");
  }, []);
  const p = info?.profile,
    blocked = busy || !!action;
  return (
    <div className="my-4">
      <div className="rounded-lg bg-teal-50 p-3">
        <b>本机推理 · {info?.options.window ?? "…"}</b>
        {p && (
          <div>
            读入 {p.prompt} 线程 · 生成 {p.generation} 线程 · 批量 {p.ubatch} ·{" "}
            {info?.loaded ? "模型已加载" : "按需加载"}
          </div>
        )}
      </div>
      {info && (
        <>
          <div className="grid grid-cols-2 gap-3 mt-4 text-sm">
            <label>
              上下文窗口
              <select
                data-testid="window"
                disabled={blocked}
                value={info.options.window}
                onChange={(e) => run("window", e.target.value)}
              >
                <option value="64K">64K（默认）</option>
                <option value="128K">128K</option>
                <option value="256K">256K</option>
              </select>
            </label>
            <label>
              模型常驻
              <select
                data-testid="residency"
                disabled={blocked}
                value={info.profile.warm ? info.options.residency : "off"}
                onChange={(e) =>
                  e.target.value === "off"
                    ? run("toggle")
                    : run("residency", e.target.value)
                }
              >
                <option value="smart">智能常驻</option>
                <option value="always">始终常驻</option>
                <option value="timed">空闲 10 分钟</option>
                <option value="off">每轮释放</option>
              </select>
            </label>
          </div>
          <div className="text-xs text-slate-500 leading-5">
            {info.profile.warm
              ? "切换会话时清除上下文，保留模型。"
              : "每轮分析完成后释放模型。"}
            {info.profile.warm &&
              (info.options.residency === "always"
                ? "内存紧张时请手动释放。"
                : "空闲且可用内存低于 2 GiB 时自动释放。")}
            <br />
            32 GB 电脑建议先用
            64K。更大窗口需要更多内存，切换窗口或缓存精度会卸载模型。
          </div>
        </>
      )}
      {p?.warm && !info?.loaded && (
        <button
          className="mt-3"
          disabled={blocked}
          data-testid="preload"
          onClick={() => run("preload")}
        >
          提前加载模型
        </button>
      )}
      {info && (
        <fieldset className="mt-3 space-y-2 text-sm">
          {(
            [
              [
                "q8",
                "Q8 上下文缓存（实验）",
                info.options.q8,
                "减少长文缓存占用。默认使用 FP16，若启动失败或准确性下降请关闭。",
              ],
              [
                "warmup",
                "跳过启动预热",
                info.options.skip_warmup,
                "省去启动时的空跑，首次读入可能变慢。切换会释放当前模型，请比较首段文字和整轮耗时。",
              ],
              [
                "stream",
                "流式输出",
                info.options.stream,
                "边生成边预览，完成后可复制和导出。",
              ],
              [
                "ngram",
                "N-gram 推测解码（实验）",
                info.options.ngram,
                "适合原文摘录。重复少时可能变慢，无需额外模型。",
              ],
              [
                "cores",
                "仅使用性能核",
                info.options.performance,
                info.fast_threads
                  ? `可用 ${info.fast_threads} 个性能核逻辑线程。两种调度分别保存测速结果。`
                  : "没有可单独使用的性能核，保持系统调度。",
              ],
            ] as const
          ).map(([key, label, checked, hint]) => (
            <label key={key} className="flex items-start gap-2 py-1">
              <input
                type="checkbox"
                className="accent-teal-700 mt-1"
                style={{ width: "auto" }}
                data-testid={key}
                checked={checked}
                onChange={() => run(key)}
                disabled={blocked || (key === "cores" && !info.fast_threads)}
              />
              <span>
                {label}
                <span className="block text-xs leading-5 text-slate-500">
                  {hint}
                </span>
              </span>
            </label>
          ))}
        </fieldset>
      )}
      <p className="text-sm">
        接通电源后先测线程，再按需测长文读入。合成测速不评估推测解码，请用同一份文档比较整轮耗时。
      </p>
      {p && p.scores.length > 0 && (
        <table className="w-full text-center text-sm mb-3">
          <thead>
            <tr>
              <th>CPU 线程</th>
              <th>读入 token/s</th>
              <th>生成 token/s</th>
            </tr>
          </thead>
          <tbody>
            {p.scores.map((s) => (
              <tr key={s.threads}>
                <td>{s.threads}</td>
                <td
                  className={
                    s.threads === p.prompt ? "font-bold text-teal-700" : ""
                  }
                >
                  {s.prompt.toFixed(1)}
                </td>
                <td
                  className={
                    s.threads === p.generation ? "font-bold text-teal-700" : ""
                  }
                >
                  {s.generation.toFixed(1)}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <p className="text-sm">
        长文测速比较每批 512、256、128 个 token 的读入速度。比当前档快至少 5%
        才切换。
      </p>
      {p && p.batches.length > 0 && (
        <table className="w-full text-center text-sm mb-3">
          <thead>
            <tr>
              <th>每批 token</th>
              <th>长文读入 token/s</th>
            </tr>
          </thead>
          <tbody>
            {p.batches.map((s) => (
              <tr
                key={s.size}
                className={s.size === p.ubatch ? "font-bold text-teal-700" : ""}
              >
                <td>
                  {s.size}
                  {s.size === p.ubatch && "（当前）"}
                </td>
                <td>{s.prompt.toFixed(1)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <div className="row flex-wrap">
        <button
          className="primary"
          data-testid="tune"
          disabled={blocked}
          onClick={() => run("tune")}
        >
          {action === "tune" ? "测速中…" : "一键测速调优"}
        </button>
        <button
          disabled={blocked}
          data-testid="batch"
          onClick={() => run("batch")}
        >
          {action === "batch" ? "测速中…" : "长文读入测速"}
        </button>
        <button disabled={blocked} onClick={() => run("reset")}>
          恢复默认
        </button>
        {info?.loaded && (
          <button disabled={blocked} onClick={() => run("unload")}>
            释放内存
          </button>
        )}
      </div>

      {error && <p className="error">{error}</p>}
    </div>
  );
}
