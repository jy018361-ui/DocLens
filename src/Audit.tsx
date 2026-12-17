import { useState, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  X,
  Download,
  Settings2,
  ExternalLink,
  ChevronLeft,
  ChevronRight,
} from "lucide-react";
import "./audit.css";

export type Part = {
  label: string;
  kind: string;
  text: string;
  warning: string;
  index?: { row: number; col: number; rows: number; image: string };
};
export type Doc = {
  name: string;
  path: string;
  key?: string;
  error?: string;
  sections?: Part[];
};
export type Jump = (
  file: number,
  part: number,
  row?: number,
  quote?: string,
) => void;
type Criteria = { col: number; op: string; value: string };
type Mapping = {
  doc: number;
  part: number;
  header: number;
  key: number;
  amount: number;
  date: number;
  currency: number;
  status: number;
  entity: number;
  extra: number;
  role: number;
  filters: Criteria[];
  facts?: Record<string, string>[];
};
export type Plan = {
  op: string;
  inputs: Mapping[];
  days: number;
  hours: number;
  min: number;
  as_of: string;
  columns: number[];
};
export type Report = {
  id: string;
  headers: string[];
  total: number;
  exceptions: number;
  plan: Plan;
  reasons: Record<string, number>;
  totals: Record<string, string>;
  matched: Record<string, string>;
  scope: [string, number, number][];
  omitted: string[];
  input_ms: number;
  query_ms: number;
  verify_ms: number;
  peak_mb: number;
};
export type Evidence = {
  coverage: [string, string][];
  refs: [string, string, string][];
};
const operations: Record<string, string> = {
  repeat: "重复付款候选",
  rows: "筛选明细",
  group: "分组汇总",
  pivot: "透视汇总",
  duplicates: "重复记录",
  aging: "账龄分析",
  reconcile: "合同、发票与付款核对",
};
const labels = {
  key: "匹配或分组键",
  amount: "金额",
  entity: "主体",
  currency: "币种",
  date: "日期",
  status: "状态",
  extra: "附加维度",
};
const ops = {
  eq: "等于",
  ne: "不等于",
  contains: "包含",
  gt: "大于",
  ge: "大于等于",
  lt: "小于",
  le: "小于等于",
  from: "日期从",
  to: "日期至",
};
const empty = (doc: number, part: number): Mapping => ({
  doc,
  part,
  header: 1,
  key: 0,
  amount: 0,
  date: 0,
  currency: 0,
  status: 0,
  entity: 0,
  extra: 0,
  role: 0,
  filters: [],
});
function pages(
  n: number,
  size: number,
  total: number,
  go: (k: number) => void,
) {
  const count = Math.max(1, Math.ceil(total / size));
  return (
    <div className="row pager">
      <button disabled={!n} onClick={() => go(n - 1)} title="上一页">
        <ChevronLeft />
      </button>
      <span>
        {n + 1} / {count} 页 · {total} 条
      </span>
      <button
        disabled={n + 1 >= count}
        onClick={() => go(n + 1)}
        title="下一页"
      >
        <ChevronRight />
      </button>
    </div>
  );
}
export function Editor({
  docs,
  seed,
  close,
  apply,
}: {
  docs: Doc[];
  seed?: Plan;
  close: () => void;
  apply: (p: Plan, title: string) => void;
}) {
  const [p, set] = useState<Plan>(
    () =>
      seed || {
        op: "repeat",
        days: 7,
        hours: 0,
        min: 3,
        columns: [],
        as_of: "",
        inputs: docs.flatMap(
          (d, i) =>
            d.sections?.flatMap((s, j) =>
              s.kind == "表格" ? [empty(i + 1, j + 1)] : [],
            ) || [],
        ),
      },
  );
  const [col, columns] = useState(p.columns.join(","));
  const patch = (v: Partial<Plan>) => set({ ...p, ...v });
  const options = docs.flatMap(
    (d, i) =>
      d.sections?.map((s, j) => ({
        s,
        i: i + 1,
        j: j + 1,
        name: d.name + " / " + s.label,
      })) || [],
  );
  return (
    <div className="shade">
      <div className="dialog editor" role="dialog" aria-label="字段设置">
        <button className="close" onClick={close} title="关闭">
          <X />
        </button>
        <h2>字段设置</h2>
        <p>
          可直接按下列规则计算，跳过模型。只处理勾选的来源。未映射的币种和主体按同一缺省值处理。
        </p>
        <div className="row">
          <select
            aria-label="计算类型"
            value={p.op}
            onChange={(e) => {
              columns("");
              patch({
                op: e.target.value,
                columns: [],
                inputs: p.inputs
                  .filter(
                    (i) =>
                      docs[i.doc - 1].sections?.[i.part - 1].kind === "表格",
                  )
                  .map((i) => ({ ...i, role: 0 })),
              });
            }}
          >
            {Object.entries(operations).map(([k, v]) => (
              <option key={k} value={k}>
                {v}
              </option>
            ))}
          </select>
          {p.op == "repeat" && (
            <>
              <input
                type="number"
                aria-label="窗口"
                min={1}
                value={p.hours || p.days}
                onChange={(e) =>
                  patch(
                    p.hours
                      ? { hours: +e.target.value }
                      : { days: +e.target.value },
                  )
                }
              />
              <select
                aria-label="时间单位"
                value={p.hours ? "h" : "d"}
                onChange={(e) =>
                  patch(
                    e.target.value == "h"
                      ? { days: 0, hours: 168 }
                      : { days: 7, hours: 0 },
                  )
                }
              >
                <option value="d">自然日</option>
                <option value="h">滚动小时</option>
              </select>
            </>
          )}
          {["repeat", "duplicates"].includes(p.op) && (
            <>
              至少
              <input
                type="number"
                min={2}
                value={p.min}
                onChange={(e) => patch({ min: +e.target.value })}
              />
              笔
            </>
          )}
          {p.op == "aging" && (
            <input
              type="date"
              value={p.as_of}
              onChange={(e) => patch({ as_of: e.target.value })}
            />
          )}
        </div>
        {options.map(({ s, i, j, name }) => {
          const m = p.inputs.find((a) => a.doc === i && a.part === j);
          if (s.kind !== "表格" && !m) return null;
          const change = (v: Partial<Mapping>) =>
            patch({
              inputs: p.inputs.map((a) => (a === m ? { ...a, ...v } : a)),
            });
          const head =
            s.text.split("\n")[(m?.header || 1) - 1]?.split("\t") || [];
          const fields = (
            <>
              <option value={0}>未指定</option>
              {head.map((h, k) => (
                <option key={k} value={k + 1}>
                  {k + 1} · {h.slice(0, 48)}
                </option>
              ))}
            </>
          );
          return (
            <section key={i + "." + j}>
              <label className="row">
                <input
                  type="checkbox"
                  checked={!!m}
                  onChange={() =>
                    patch({
                      inputs: m
                        ? p.inputs.filter((a) => a !== m)
                        : [...p.inputs, empty(i, j)],
                    })
                  }
                />
                <b>
                  {i}.{j}　{name}
                </b>
              </label>
              {m && (
                <>
                  {p.op == "reconcile" && (
                    <select
                      aria-label="角色"
                      value={m.role}
                      onChange={(e) => change({ role: +e.target.value })}
                    >
                      {["选择角色", "合同", "发票", "付款"].map((v, k) => (
                        <option key={v} value={k}>
                          {v}
                        </option>
                      ))}
                    </select>
                  )}
                  {s.kind == "表格" ? (
                    <>
                      <label>
                        表头在已读取区域的第{" "}
                        <input
                          aria-label="表头行"
                          type="number"
                          min={1}
                          max={60}
                          value={m.header}
                          onChange={(e) => change({ header: +e.target.value })}
                        />{" "}
                        行
                      </label>
                      <div className="fieldGrid">
                        {Object.entries(labels).map(([k, v]) => (
                          <label key={k}>
                            {v}
                            <select
                              value={m[k as keyof typeof labels]}
                              onChange={(e) => change({ [k]: +e.target.value })}
                            >
                              {fields}
                            </select>
                          </label>
                        ))}
                      </div>
                      {m.filters.map((f, k) => {
                        const update = (v: Partial<Criteria>) =>
                          change({
                            filters: m.filters.map((a) =>
                              a === f ? { ...a, ...v } : a,
                            ),
                          });
                        return (
                          <div className="row" key={k}>
                            <select
                              value={f.col}
                              onChange={(e) => update({ col: +e.target.value })}
                            >
                              {fields}
                            </select>
                            <select
                              value={f.op}
                              onChange={(e) => update({ op: e.target.value })}
                            >
                              {Object.entries(ops).map(([k, v]) => (
                                <option key={k} value={k}>
                                  {v}
                                </option>
                              ))}
                            </select>
                            <input
                              placeholder="条件值"
                              value={f.value}
                              onChange={(e) =>
                                update({ value: e.target.value })
                              }
                            />
                            <button
                              onClick={() =>
                                change({
                                  filters: m.filters.filter((a) => a !== f),
                                })
                              }
                            >
                              <X />
                            </button>
                          </div>
                        );
                      })}
                      <button
                        onClick={() =>
                          change({
                            filters: [
                              ...m.filters,
                              { col: 1, op: "eq", value: "" },
                            ],
                          })
                        }
                      >
                        ＋ 添加筛选条件
                      </button>
                    </>
                  ) : (
                    <p>
                      沿用上次摘录的 {m.facts?.length || 0}{" "}
                      条原文，重新校验证据。
                    </p>
                  )}
                </>
              )}
            </section>
          );
        })}
        {p.op != "pivot" && (
          <label>
            输出列顺序 ·{" "}
            {["group", "reconcile"].includes(p.op)
              ? "汇总结果列号"
              : "原始相对列号"}
            <input
              value={col}
              onChange={(e) => columns(e.target.value)}
              placeholder="例如 3,1,2　留空输出全部"
            />
          </label>
        )}
        <div className="row">
          <small>涉及合同或发票图片的首次核对请用提示词提问。</small>
          <span className="grow" />
          <button
            className="green bordered"
            disabled={
              !p.inputs.length || (!!col && !/^\d+([,，]\d+)*$/.test(col))
            }
            onClick={() =>
              apply(
                { ...p, columns: col ? col.split(/[,，]/).map(Number) : [] },
                operations[p.op],
              )
            }
          >
            按此口径计算
          </button>
        </div>
      </div>
    </div>
  );
}

type ResultPage = { rows: [number, string[]][]; count: number };
type Sources = {
  rows: [string, string, number, number, number, number][];
  count: number;
};
export function Results({
  report: r,
  session,
  jump,
  edit,
  save,
  busy,
}: {
  report: Report;
  session: string;
  jump: Jump;
  edit: (p: Plan) => void;
  save: (id: string, x: boolean) => void;
  busy: boolean;
}) {
  const [offset, go] = useState(0),
    [query, filter] = useState(""),
    [exceptions, toggle] = useState(false),
    [data, set] = useState<ResultPage>(),
    [error, warn] = useState(""),
    [source, choose] = useState<number>(),
    [index, seek] = useState(0),
    [refs, read] = useState<Sources>();
  const id = r.id;
  useEffect(() => {
    let active = true;
    set(undefined);
    warn("");
    choose(undefined);
    const t = setTimeout(
      () =>
        invoke<ResultPage>("results", {
          session,
          id,
          exceptions,
          offset,
          query,
        })
          .then((v) => {
            if (active) set(v);
          })
          .catch((e) => {
            if (active) warn(String(e));
          }),
      120,
    );
    return () => {
      active = false;
      clearTimeout(t);
    };
  }, [id, session, exceptions, offset, query]);
  useEffect(() => {
    let active = true;
    read(undefined);
    if (source)
      invoke<Sources>("results", {
        session,
        id,
        exceptions,
        offset: index,
        query: "",
        source,
      })
        .then((v) => {
          if (active) read(v);
        })
        .catch((e) => {
          if (active) warn(String(e));
        });
    return () => {
      active = false;
    };
  }, [source, index, id, session, exceptions]);
  const heads = exceptions ? ["原因", "来源", "原文"] : r.headers;
  const totals = (m: Record<string, string>) =>
    Object.entries(m)
      .map(([k, v]) => k + "　" + v)
      .join("　/　") || "—";
  return (
    <div className="ledger">
      <div className="row">
        <button
          aria-pressed={!exceptions}
          onClick={() => {
            toggle(false);
            filter("");
            go(0);
          }}
        >
          结果 {r.total}
        </button>
        <button
          aria-pressed={exceptions}
          onClick={() => {
            toggle(true);
            filter("");
            go(0);
          }}
        >
          复核与排除 {r.exceptions}
        </button>
        <span className="grow" />
        <button disabled={busy} onClick={() => edit(r.plan)}>
          <Settings2 />
          调整口径
        </button>
        <button
          className="green bordered"
          disabled={busy}
          onClick={() => save(id, exceptions)}
        >
          <Download />
          {exceptions ? "导出复核与排除" : "导出全部明细"}
        </button>
      </div>
      <details>
        <summary>核对范围、金额与执行记录</summary>
        <p>读取资料 → 确认口径 → 执行 → 校验 → 交付</p>
        <div>参与合计　{totals(r.totals)}</div>
        <div>结果所含原行合计　{totals(r.matched)}</div>
        {Object.entries(r.reasons).map(([k, v]) => (
          <span key={k}>
            {k} {v}　
          </span>
        ))}
        <div>
          {r.scope.map(([ref, n, m]) => (
            <button
              key={ref}
              onClick={() => jump(+ref.split(".")[0], +ref.split(".")[1])}
            >
              {ref} · 参与 {m} / {n}
            </button>
          ))}
        </div>
        {!!r.omitted.length && <p>未纳入　{r.omitted.join("、")}</p>}
        <small>
          结果 {id.slice(0, 10)} · 输入 {r.input_ms} ms · 查询 {r.query_ms} ms ·
          校验 {r.verify_ms} ms · 采样峰值 {r.peak_mb} MB
        </small>
      </details>
      <div className="row">
        <input
          type="search"
          value={query}
          placeholder="筛选预览，导出仍含全部行"
          onChange={(e) => {
            filter(e.target.value);
            go(0);
          }}
        />
        <span className="grow" />
        {data && pages(offset, 40, data.count, go)}
      </div>
      {error && <p className="error">{error}</p>}
      {refs && (
        <div className="reference">
          <div className="row">
            <b>第 {source} 条的原始记录</b>
            <span className="grow" />
            {pages(index, 40, refs.count, seek)}
            <button onClick={() => choose(undefined)}>
              <X />
            </button>
          </div>
          {refs.rows.map(([loc, text, f, p, row, role], j) => (
            <div key={j}>
              <button onClick={() => jump(f, p, row, text)}>
                <ExternalLink />
                {["", "合同", "发票", "付款"][role]} {loc}
              </button>
              <pre>{text}</pre>
            </div>
          ))}
        </div>
      )}
      <div className="scrollGrid" key={offset + "-" + exceptions + "-" + query}>
        <table>
          <thead>
            <tr>
              <th>来源</th>
              {heads.map((h, i) => (
                <th key={i}>{h}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {data?.rows.map(([n, cells]) => (
              <tr key={n}>
                <td>
                  <button
                    title="回查原始记录"
                    onClick={() => {
                      choose(n);
                      seek(0);
                    }}
                  >
                    {n}
                    <ExternalLink />
                  </button>
                </td>
                {cells.map((v, i) => (
                  <td key={i}>{v}</td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
        {data && !data.count && <p>没有匹配记录</p>}
      </div>
    </div>
  );
}
export function References({ items, jump }: { items: Evidence; jump: Jump }) {
  const link = (id: string, text: string, q = "") => (
    <button
      disabled={!id}
      onClick={() => jump(+id.split(".")[0], +id.split(".")[1], 1, q)}
    >
      {id} {text} {q}
    </button>
  );
  return (
    <details className="ledger">
      <summary>
        送审范围 {items.coverage.length} 段 · 原文命中{" "}
        {items.refs.filter((a) => a[1] == "原文命中").length} 处
      </summary>
      <small>原文命中仅说明引文存在，结论仍需复核。</small>
      <div className="reference">
        {items.refs.map(([id, text, q], i) => (
          <div key={i}>{link(id, text, q)}</div>
        ))}
      </div>
      <div className="reference">
        {items.coverage.map(([id, text]) => (
          <span key={id}>{link(id, text)}</span>
        ))}
      </div>
    </details>
  );
}

type View = {
  count: number;
  rows: [number, [string, string, string, string?][]][];
  jpg?: string;
  size: number[];
  lines: { text: string; rect: number[]; score: number }[];
};
export function Inspect({
  session,
  doc,
  part,
  query,
  row,
  quote,
}: {
  session: string;
  doc: Doc;
  part: number;
  query: string;
  row: number;
  quote: string;
}) {
  const [page, go] = useState(Math.floor((row - 1) / 60)),
    [data, set] = useState<View>(),
    [error, warn] = useState(""),
    [active, focus] = useState(-1);
  const s = doc.sections![part];
  const [last, remember] = useState(query);
  useEffect(() => {
    if (last !== query) {
      go(0);
      remember(query);
    }
  }, [query, last]);
  useEffect(() => {
    let live = true;
    set(undefined);
    const timer = setTimeout(
      () =>
        invoke<View>("inspect_source", {
          session,
          name: doc.name,
          key: doc.key,
          part,
          page,
          query,
        })
          .then((v) => {
            if (live) set(v);
          })
          .catch((e) => {
            if (live) warn(String(e));
          }),
      100,
    );
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [session, doc, part, page, query]);
  useEffect(() => {
    if (data)
      document
        .querySelector(".preview .targetRow")
        ?.scrollIntoView({ block: "center" });
  }, [data]);
  if (error) return <p className="error">{error}</p>;
  if (!data) return <small>读取原始记录…</small>;
  if (data.jpg)
    return (
      <>
        <div className="ocrFrame">
          <img alt="OCR 识别位置" src={"data:image/jpeg;base64," + data.jpg} />
          {data.lines.map(({ rect: [x, y, r, b], score, text }, k) => (
            <button
              key={k}
              title={text + " · " + Math.round(score * 100) + "%"}
              aria-label={text}
              onClick={() => focus(k)}
              className={
                active === k ||
                (quote && quote.includes(text)) ||
                (query && text.includes(query))
                  ? "hit"
                  : score < 0.85
                    ? "low"
                    : ""
              }
              style={{
                left: (x * 100) / data.size[0] + "%",
                top: (y * 100) / data.size[1] + "%",
                width: ((r - x) * 100) / data.size[0] + "%",
                height: ((b - y) * 100) / data.size[1] + "%",
              }}
            />
          ))}
        </div>
        <p>
          {data.lines[active]
            ? data.lines[active].text +
              " · 置信度 " +
              Math.round(data.lines[active].score * 100) +
              "%"
            : "点选文字框查看识别结果，橙色标记低置信度"}
        </p>
        <pre>{s.text}</pre>
      </>
    );
  return (
    <div className="ledger">
      {!s.index?.row && (
        <p className="warn">旧缓存仅有相对位置，重新添加原件可建立坐标。</p>
      )}
      {pages(page, 60, data.count, go)}
      <div className="scrollGrid">
        <table>
          <tbody>
            {data.rows.map(([n, cells], k) => (
              <tr
                key={k}
                className={
                  !query && page * 60 + k === row - 1 ? "targetRow" : ""
                }
              >
                <th>{n}</th>
                {cells.map(([col, value, t, original], i) => (
                  <td
                    title={
                      col +
                      n +
                      " · " +
                      t +
                      (original ? "　原始值 " + original : "")
                    }
                    key={i}
                  >
                    <small>
                      {col}
                      {n}
                    </small>
                    <br />
                    {value}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}
