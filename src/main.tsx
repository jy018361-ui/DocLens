import { memo, useState, useRef, useEffect } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import Markdown from "react-markdown";
import gfm from "remark-gfm";
import {
  ScanText,
  Files,
  FileText,
  FileSpreadsheet,
  FileImage,
  ArrowUp,
  ArrowUpRight,
  BookmarkPlus,
  BookOpen,
  ChevronDown,
  ChevronRight,
  Clock3,
  Copy,
  Cpu,
  Download,
  FileUp,
  FolderOpen,
  History,
  LoaderCircle,
  MessageSquare,
  Paperclip,
  Pause,
  Play,
  Plus,
  RotateCw,
  ShieldCheck,
  Sparkles,
  Square,
  Trash2,
  X,
  Check,
  TriangleAlert,
  PanelLeft,
  Search,
} from "lucide-react";
import { presets } from "./templates";
import { Installer } from "./Installer";
import { Updates } from "./Updates";
import { Speed, Times, type Stats, type Perf } from "./Speed";
import "./style.css";

import {
  Editor,
  Results,
  References,
  Inspect,
  type Doc,
  type Report,
  type Plan,
  type Jump,
  type Evidence,
} from "./Audit";
type Turn = {
  audit?: Report;
  manual?: Plan;
  instruction?: string;
  evidence?: Evidence;
  q: string;
  a: string;
  error?: string;
  files: string[];
  keys: string[];
  pending?: boolean;
  stats?: Stats;
};
type Chat = {
  memo?: string;
  memoryFrom?: number;
  id: string;
  title: string;
  docs: Doc[];
  turns: Turn[];
};
type Summary = { id: string; title: string; updated: number };
type Progress = {
  stage: string;
  current: number;
  total: number;
  detail: string;
};
const empty = (): Chat => ({
  id: crypto.randomUUID(),
  title: "新任务",
  docs: [],
  turns: [],
});
const formats = "PDF · Word · Excel · PPT · 图片 · CSV · 文本 · ZIP";
const titleOf = (s: string) => s.trim().replace(/\s+/g, " ").slice(0, 32);
const nameOf = (p: string) => p.split(/[\\/]/).pop()!;
const fresh = (): Progress => ({
  stage: "正在读取",
  current: 0,
  total: 0,
  detail: "",
});
const hist = <T,>(action: string, id = "", body?: unknown) =>
  invoke<T>("history", { action, id, body });
const actions = {
  重复付款检查:
    "按付款主体、供应商编号、币种和付款金额，检查连续 7 个自然日内至少 3 笔同额付款，排除取消记录，列出所有命中明细。",
  三方金额核对:
    "按合同编号、主体和币种核对合同金额、累计开票与付款。退款用有符号金额。列出差异、缺少匹配和待复核记录。",
  逐页审阅:
    "逐页审阅合同和补充协议，摘录限制、触发条件及例外，每项列明出处和对应原文。无法确认的单列待复核。",
  跨文件核对:
    "交叉核对所有附件中的编号、主体、日期和金额。用表格列出匹配依据、差异及各文件的原文位置，单列无法匹配的记录。",
  关键信息摘录:
    "从全部资料中提取涉及的主体、日期、金额和关键条款，按事项合并整理并标明来源文件及页码。",
  异常事项分析:
    "找出这些资料中的异常金额、日期冲突和缺失信息，区分已核实的事实与需要进一步核对的事项。",
};
function fileIcon(n: string) {
  if (/\.(xlsx?|xlsb|xlsm|ods|csv|tsv)$/i.test(n))
    return <FileSpreadsheet className="green" />;
  if (/\.(jpe?g|png|tiff?|bmp|webp)$/i.test(n))
    return <FileImage className="violet" />;
  return <FileText className={/\.pdf$/i.test(n) ? "red" : "blue"} />;
}
function raw(d: Doc) {
  return (
    d.sections
      ?.map(
        (p) =>
          "【" +
          p.label +
          "】" +
          (p.warning ? "  " + p.warning : "") +
          "\n" +
          p.text,
      )
      .join("\n\n") || ""
  );
}
function note(d: Doc) {
  return d.sections?.filter((p) => p.warning).length || 0;
}
function outputs(
  content: string,
  name: string,
  show: (s: string) => void,
  full?: () => Promise<string>,
  answer = false,
) {
  async function save(ext: string) {
    try {
      const fname = name.replace(/[\\/:*?"<>|\n\r]/g, "_").slice(0, 56);
      if (
        await invoke("export", {
          name: fname + "." + ext,
          content: full ? await full() : content,
        })
      )
        show("已保存 " + fname + "." + ext);
    } catch (e) {
      show(String(e));
    }
  }
  return (
    <div className="output">
      <button
        disabled={!content}
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(full ? await full() : content);
            show("已复制");
          } catch {
            show("复制失败");
          }
        }}
      >
        <Copy />
        复制
      </button>
      <button disabled={!content} onClick={() => save("xlsx")}>
        <FileSpreadsheet />
        {answer ? "导出回答 Excel" : "导出 Excel"}
      </button>
      <button disabled={!content} onClick={() => save("docx")}>
        <Download />
        Word
      </button>
    </div>
  );
}
function Preview({
  session,
  target,
  doc,
  reindex,
  close,
  show,
}: {
  reindex: () => void;
  session: string;
  target: { part: number; row: number; quote: string };
  doc: Doc;
  close: () => void;
  show: (s: string) => void;
}) {
  const [query, filter] = useState(""),
    [index, move] = useState(target.part),
    [slice, seek] = useState(() =>
      Math.max(
        0,
        Math.floor(
          (doc.sections?.[target.part]?.text.indexOf(target.quote) || 0) /
            24000,
        ),
      ),
    );
  const pages = doc.sections || [];
  const list = pages.filter(
    (p) =>
      !query ||
      p.kind === "表格" ||
      p.label.includes(query) ||
      p.text.includes(query),
  );
  const p = list[index] || list[0],
    size = 24000,
    inspect = p && (p.kind === "表格" || p.index?.image),
    count = inspect ? 1 : Math.max(1, Math.ceil((p?.text.length || 0) / size));
  return (
    <div
      className="shade"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) close();
      }}
    >
      <section className="preview" role="dialog" aria-label="文件原文">
        <div className="bar">
          {fileIcon(doc.name)}
          <b className="cut">{doc.name}</b>
          <span className="grow" />
          <button onClick={close} title="关闭">
            <X />
          </button>
        </div>
        {doc.key?.startsWith("v2:") && (
          <button onClick={reindex}>校验原件并补建索引</button>
        )}
        {doc.error && <p className="error">{doc.error}</p>}
        <div className="search">
          <Search />
          <input
            placeholder="搜索标题或原文"
            value={query}
            onChange={(e) => {
              filter(e.target.value);
              move(0);
              seek(0);
            }}
          />
          <small>
            {list.length} / {pages.length} 段
          </small>
        </div>
        {list.length > 0 && (
          <select
            value={index}
            onChange={(e) => {
              move(Number(e.target.value));
              seek(0);
            }}
          >
            {list.map((v, i) => (
              <option key={i} value={i}>
                {v.warning ? "⚠ " : ""}
                {v.label} · {v.kind}
              </option>
            ))}
          </select>
        )}
        {p?.warning && <div className="warn">{p.warning}</div>}
        <div className="source" key={index + "-" + slice + "-" + query}>
          {inspect ? (
            <Inspect
              key={pages.indexOf(p)}
              session={session}
              doc={doc}
              part={pages.indexOf(p)}
              query={query}
              row={pages.indexOf(p) === target.part ? target.row : 1}
              quote={target.quote}
            />
          ) : (
            <pre>
              {p
                ? p.text.slice(slice * size, (slice + 1) * size) ||
                  "此部分没有提取到文字"
                : pages.length
                  ? "没有匹配内容"
                  : "等待解析完成"}
            </pre>
          )}
        </div>
        {count > 1 && (
          <div className="bar">
            <button disabled={slice === 0} onClick={() => seek(slice - 1)}>
              上一段
            </button>
            {slice + 1} / {count}
            <button
              disabled={slice + 1 >= count}
              onClick={() => seek(slice + 1)}
            >
              下一段
            </button>
          </div>
        )}
        {outputs(
          raw(doc),
          doc.name + "_原文",
          show,
          pages.some((p) => (p.index?.rows || 0) > 60)
            ? async () =>
                raw(
                  await invoke<Doc>("read_source", {
                    name: doc.name,
                    key: doc.key,
                    session,
                    full: true,
                  }),
                )
            : undefined,
        )}
      </section>
    </div>
  );
}
const CompletedAnswer = memo(function CompletedAnswer({
  text,
}: {
  text: string;
}) {
  return (
    <div className="answer">
      <Markdown
        remarkPlugins={[gfm]}
        components={{
          img: () => null,
          a: ({ children }) => <span>{children}</span>,
        }}
      >
        {text}
      </Markdown>
    </div>
  );
});

function App() {
  const [draft, setDraft] = useState("");
  const live = useRef<{ id: string; start: number; first?: number } | null>(
    null,
  );
  const follow = useRef(true);
  const [chat, setChat] = useState<Chat>(empty),
    [history, setHistory] = useState<Summary[]>([]);
  const [task, setTask] = useState(""),
    [templates, save] = useState<Record<string, string>>(() =>
      JSON.parse(localStorage.getItem("prompts") || "{}"),
    );
  const [modal, open] = useState(""),
    [title, setTitle] = useState(""),
    [model, setModel] = useState(false),
    [engine, setEngine] = useState<Perf>(),
    [memoDraft, setMemoDraft] = useState(""),
    [forget, setForget] = useState(false),
    [notice, show] = useState(""),
    [drag, setDrag] = useState(false);
  const [busy, work] = useState(""),
    [paused, pause] = useState(false),
    [prog, progress] = useState(fresh),
    [elapsed, time] = useState(0),
    [focus, select] = useState(""),
    [hidden, hide] = useState(false),
    [current, file] = useState("");
  const [deleted, ask] = useState(""),
    [small, collapse] = useState(false);
  const stop = useRef(false),
    lock = useRef(false),
    input = useRef<HTMLTextAreaElement>(null),
    end = useRef<HTMLDivElement>(null);
  const all = { ...actions, ...presets, ...templates },
    docs = chat.docs,
    selected = docs.find((d) => d.path === focus);
  const [seed, edit] = useState<Plan>(),
    [target, point] = useState({ part: 0, row: 1, quote: "" });
  const jump: Jump = (f, p, row = 1, quote = "") => {
    if (!docs[f - 1]?.sections?.[p - 1]) return;
    point({ part: p - 1, row, quote });
    select(docs[f - 1].path);
  };
  const valid = (t: Turn) =>
    t.files.every(
      (n, i) => docs[i]?.name === n && docs[i]?.key === t.keys?.[i],
    );
  async function deliver(id: string, exceptions: boolean) {
    if (!begin("导出")) return;
    try {
      await invoke("control", { action: 0 });
      const v = await invoke<{ sheets: number; ms: number } | null>("deliver", {
        session: chat.id,
        id,
        exceptions,
      });
      if (v) show("已回读校验 " + v.sheets + " 张工作表 · " + v.ms + " ms");
    } catch (e) {
      show(String(e));
    } finally {
      finish();
    }
  }
  const list = () =>
    hist<Summary[]>("list")
      .then(setHistory)
      .catch((e) => show(String(e)));
  const refresh = () =>
    invoke<boolean>("model_status")
      .then(setModel)
      .catch(() => setModel(false));
  useEffect(() => {
    if (!model || busy || modal === "model") return;
    let active = true;
    const poll = () =>
      invoke<Perf>("performance", { action: "status" })
        .then((v) => {
          if (active) setEngine(v);
        })
        .catch(() => {});
    void poll();
    const timer = setInterval(poll, 15000);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, [model, busy, modal, chat.id]);
  async function persist(c: Chat) {
    setChat(c);
    const slim = { ...c, docs: c.docs.map(({ sections, ...rest }) => rest) };
    await hist("save", c.id, slim);
    await list();
  }
  function begin(label: string) {
    if (lock.current) return false;
    lock.current = true;
    stop.current = false;
    pause(false);
    work(label);
    progress(fresh());
    time(0);
    return true;
  }
  function finish() {
    lock.current = false;
    work("");
    file("");
    pause(false);
  }
  async function parse(c: Chat) {
    if (!begin("解析")) return;
    try {
      await invoke("control", { action: 0 });
      await persist(c);
      for (let i = 0; i < c.docs.length && !stop.current; i++) {
        const d = c.docs[i];
        if (d.sections && !d.error) continue;
        file(d.path);
        progress(fresh());
        let next: Doc;
        try {
          const doc = await invoke<Doc>("recognize", { path: d.path });
          const bad = doc.sections?.filter((p) =>
            ["失败", "跳过"].includes(p.kind),
          );
          const error = !doc.sections?.some((p) => p.text.trim())
            ? "未读取到文字，请检查文件"
            : bad?.length
              ? bad.length + " 个附件未解析，请查看原文并修复源文件"
              : undefined;
          next = { ...doc, path: d.path, error };
        } catch (e) {
          next = {
            ...d,
            error: stop.current ? "已中断，可继续解析" : String(e),
          };
        }
        c = { ...c, docs: c.docs.map((x, j) => (j === i ? next : x)) };
        await persist(c);
      }
    } catch (e) {
      show("任务保存失败：" + String(e));
    } finally {
      finish();
    }
  }
  function add(paths: string[]) {
    if (lock.current) {
      show("请先等待当前操作完成");
      return;
    }
    const batch = Array.from(new Set(paths)).filter(
      (p) => !docs.some((d) => d.path === p),
    );
    if (!batch.length) {
      if (paths.length) show("该文件已在本会话中");
      return;
    }
    const extra = batch.map((path) => ({ path, name: nameOf(path) }));
    const next = {
      ...chat,
      title: docs.length ? chat.title : titleOf(extra[0].name),
      docs: [...docs, ...extra],
    };
    collapse(false);
    void parse(next);
  }
  const latest = useRef(add);
  latest.current = add;
  const pick = () =>
    invoke<string[]>("pick")
      .then((paths) => latest.current(paths))
      .catch((e) => show(String(e)));
  useEffect(() => {
    requestAnimationFrame(async () => {
      await invoke("startup_times", { stage: "paint" }).catch(() => {});
      requestAnimationFrame(
        () => void invoke("startup_times", { stage: "ready" }).catch(() => {}),
      );
    });
    list();
    refresh();
    const id = setInterval(refresh, 20000);
    const dragger = getCurrentWebview().onDragDropEvent((e) => {
      setDrag(["enter", "over"].includes(e.payload.type));
      if (e.payload.type === "drop") latest.current(e.payload.paths);
    });
    const listener = listen<Progress>("work-progress", (e) =>
      progress(e.payload),
    );
    const stream = listen<{ id: string; text: string }>(
      "answer-preview",
      ({ payload }) => {
        const turn = live.current;
        if (!turn || turn.id !== payload.id || stop.current) return;
        if (!payload.text) turn.first = undefined;
        else turn.first ??= (performance.now() - turn.start) / 1000;
        setDraft(payload.text);
      },
    );
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        open("");
        select("");
      }
    };
    window.addEventListener("keydown", key);
    return () => {
      clearInterval(id);
      dragger.then((f) => f());
      listener.then((f) => f());
      stream.then((f) => f());
      window.removeEventListener("keydown", key);
    };
  }, []);
  useEffect(() => {
    if (notice) {
      const t = setTimeout(() => show(""), 5000);
      return () => clearTimeout(t);
    }
  }, [notice]);
  useEffect(() => {
    if (busy && !paused) {
      const t = setInterval(() => time((s) => s + 1), 1000);
      return () => clearInterval(t);
    }
  }, [busy, paused]);
  useEffect(() => {
    if (!draft || follow.current) end.current?.scrollIntoView({ block: "end" });
  }, [chat.turns, chat.id, draft]);
  async function tune(mode: "tune" | "batch" | "preload") {
    const preload = mode === "preload";
    if (!begin(preload ? "提前加载" : "测速")) throw Error("请先完成当前任务");
    open("");
    try {
      await invoke("control", { action: 0 });
      const result = await invoke<Perf>("performance", {
        action: mode,
        session: chat.id,
      });
      if (preload) {
        show(
          result.preload_s
            ? `模型已就绪，提前加载用时 ${result.preload_s.toFixed(1)} 秒`
            : "模型已就绪",
        );
        return result;
      }
      show(
        mode === "batch"
          ? `长文测速完成，当前读入批量为 ${result.profile.ubatch}`
          : "测速完成，已应用推荐线程数",
      );
      open("model");
      return result;
    } catch (e) {
      show(String(e));
      throw e;
    } finally {
      finish();
    }
  }
  const clearContext = () => invoke("clear_context").catch(() => {});
  async function saveMemory() {
    if (!begin("保存记忆")) return;
    try {
      const next = {
        ...chat,
        memo: memoDraft.trim(),
        memoryFrom: forget ? chat.turns.length : chat.memoryFrom,
      };
      if (forget || next.memo !== chat.memo) await clearContext();
      await persist(next);
      open("");
      show(forget ? "后续提问将从本轮起重新记忆" : "已保存本会话口径");
    } catch (e) {
      show(String(e));
    } finally {
      finish();
    }
  }
  async function restore(id: string) {
    if (!begin("恢复")) return;
    try {
      if (id !== chat.id) await clearContext();
      const c = await hist<Chat>("read", id);
      for (const d of c.docs)
        if (d.key) {
          try {
            d.sections = (
              await invoke<Doc>("read_source", {
                session: id,
                key: d.key,
                name: d.name,
              })
            ).sections;
          } catch {
            d.error = "缓存已清理，请重新解析";
          }
        }
      c.turns = c.turns.map((t) =>
        t.pending ? { ...t, pending: false, error: "任务中断，可继续分析" } : t,
      );
      setChat(c);
      setTask("");
      select("");
      collapse(false);
    } catch (e) {
      show(String(e));
    } finally {
      finish();
    }
  }
  function reset() {
    if (lock.current) return;
    void clearContext();
    setChat(empty());
    setTask("");
    select("");
    collapse(false);
    open("");
  }
  const failed = docs.filter((d) => d.error || !d.sections);
  async function send(q = task, manual?: Plan, retry?: string) {
    if (lock.current || !q.trim()) return;
    if (!docs.length) {
      pick();
      return;
    }
    if (failed.length) {
      show("部分文件未完成解析，请重试或移出后再提问");
      return;
    }
    if (!model && !manual) {
      open("model");
      return;
    }
    if (!begin("分析")) return;
    const started = performance.now();
    const request: { id: string; start: number; first?: number } = {
      id: crypto.randomUUID(),
      start: started,
    };
    live.current = request;
    follow.current = true;
    const remembered = chat.turns.slice(chat.memoryFrom ?? 0);
    const previous = remembered.at(-1);
    const question =
      previous?.error?.includes("请确认口径") &&
      valid(previous) &&
      previous.files.length === docs.length &&
      !manual
        ? previous
        : undefined;
    const turn: Turn = {
      instruction:
        retry ??
        (question
          ? [
              question.instruction || question.q,
              question.error,
              "用户补充 " + q.trim(),
            ].join("\n")
          : q.trim()),
      q: q.trim(),
      manual,
      a: "",
      pending: true,
      files: docs.map((d) => d.name),
      keys: docs.map((d) => d.key!),
    };
    const c = { ...chat, title: chat.turns.length ? chat.title : titleOf(q) };
    const changed = (v: Partial<Turn>) => ({
      ...c,
      turns: [...chat.turns, { ...turn, ...v }],
    });
    try {
      await invoke("control", { action: 0 });
      await persist(changed({}));
      setTask("");
      let result;
      try {
        const { answer, stats, audit, evidence } = await invoke<{
          audit?: Report;
          evidence?: Evidence;
          answer: string;
          stats: Omit<Stats, "elapsed">;
        }>("analyze", {
          manual,
          parent: [...remembered]
            .reverse()
            .find((t) => valid(t) && t.keys.length === docs.length && t.audit)
            ?.audit?.id,
          session: chat.id,
          requestId: request.id,
          sources: docs.map((d) => [d.name, d.key]),
          task: turn.instruction,
        });
        if (stop.current) throw Error("已取消分析");
        result = changed({
          a: answer,
          audit,
          evidence,
          stats: stats
            ? {
                ...stats,
                first_s: request.first,
                elapsed: (performance.now() - started) / 1000,
              }
            : undefined,
          pending: false,
        });
      } catch (e) {
        result = changed({ pending: false, error: String(e) });
      }
      live.current = null;
      setDraft("");
      await persist(result);
    } catch (e) {
      show("保存失败：" + String(e));
    } finally {
      live.current = null;
      setDraft("");
      finish();
    }
  }
  function useTemplate(s: string) {
    setTask(s);
    open("");
    setTimeout(() => input.current?.focus(), 0);
  }
  function store(next: Record<string, string>) {
    localStorage.setItem("prompts", JSON.stringify(next));
    save(next);
    open("");
    setTitle("");
  }
  async function reindex(d: Doc) {
    if (!begin("补建索引")) return;
    select("");
    try {
      await invoke("control", { action: 0 });
      const v = await invoke<Doc>("recognize", {
        path: d.path,
        expected: d.key,
      });
      if (
        !v.sections?.some((p) => p.text.trim()) ||
        v.sections.some((p) => ["失败", "跳过"].includes(p.kind))
      )
        throw Error("部分资料无法读取，保留旧缓存");
      await persist({
        ...chat,
        docs: docs.map((item) => (item === d ? { ...v, path: d.path } : item)),
      });
      show("原件校验通过，已补建索引");
    } catch (e) {
      show(String(e));
    } finally {
      finish();
    }
  }
  async function remove(d: Doc) {
    if (lock.current) return;
    void clearContext();
    const c = { ...chat, docs: docs.filter((x) => x !== d) };
    if (!c.docs.length && !c.turns.length) {
      await hist("delete", chat.id);
      reset();
      await list();
    } else await persist(c);
  }
  const state = (d: Doc) =>
    d.path === current
      ? "解析中"
      : d.error
        ? "需检查"
        : !d.sections
          ? "等待解析"
          : note(d)
            ? note(d) + " 处提示"
            : d.sections.length + " 段 · 已读取";
  const idx = docs.findIndex((d) => d.path === current);
  return (
    <div className={"layout " + (hidden ? "hiddenNav" : "")}>
      {!hidden && (
        <aside>
          <div className="brand">
            <span className="mark">
              <ScanText size={23} />
            </span>
            DocLens <small>本地版</small>
          </div>
          <button className="new" disabled={!!busy} onClick={reset}>
            <Plus />
            新建会话
          </button>
          <button className="nav" onClick={() => open("templates")}>
            <BookOpen />
            业务模板
            <span className="grow" />
            <small>{Object.keys(all).length}</small>
          </button>
          <div className="sub">
            <History />
            历史会话
          </div>
          <nav>
            {history.length === 0 && <p>添加文件后自动保存</p>}
            {history.map((h) => (
              <div
                className={"item " + (h.id === chat.id ? "current" : "")}
                key={h.id}
              >
                <button
                  title={h.title}
                  disabled={!!busy}
                  onClick={() => restore(h.id)}
                >
                  <MessageSquare />
                  <span className="cut">{h.title}</span>
                </button>
                <button
                  disabled={!!busy}
                  title="删除会话"
                  onClick={() => {
                    ask(h.id);
                    open("delete");
                  }}
                >
                  <Trash2 />
                </button>
              </div>
            ))}
          </nav>
          <button
            className="engine"
            onClick={() => {
              refresh();
              open("model");
            }}
          >
            <Cpu size={21} />
            <span>
              Qwen3.6 · 35B
              <small>
                <i className={model && engine?.loaded ? "on" : ""} />
                {!model
                  ? "点击安装模型"
                  : busy === "提前加载" ||
                      (busy === "分析" && prog.stage.includes("加载"))
                    ? "模型加载中…"
                    : (engine?.loaded ? "模型已就绪" : "按需加载") +
                      (engine ? " · " + engine.options.window : "")}
              </small>
            </span>
            <ChevronRight />
          </button>
        </aside>
      )}
      <main>
        <header>
          <button title="切换侧栏" onClick={() => hide(!hidden)}>
            <PanelLeft size={18} />
          </button>
          <b className="cut">{chat.title}</b>
          <span className="grow" />
          <Updates busy={!!busy || !!task.trim()} />
          <div className="safe">
            <ShieldCheck />
            文件在本机处理
          </div>
          {hidden && (
            <button onClick={() => open("model")}>
              <Cpu />
              模型
            </button>
          )}
          <button disabled={!!busy} className="bordered" onClick={pick}>
            <Plus />
            添加文件
          </button>
        </header>
        <section
          className="scroll"
          onScroll={(event) => {
            const el = event.currentTarget;
            follow.current =
              el.scrollHeight - el.scrollTop - el.clientHeight < 80;
          }}
        >
          <div className="thread">
            {!docs.length && !chat.turns.length && (
              <div className="intro">
                <div className="docart">
                  <FileText />
                  <span>
                    <ScanText />
                  </span>
                  <FileSpreadsheet />
                </div>
                <h1>今天要处理哪些资料？</h1>
                <p>所有上传的文件都会加入当前会话，可以随时追加资料。</p>
                <button disabled={!!busy} className="drop" onClick={pick}>
                  <FileUp size={25} />
                  <b>
                    拖入文件，或 <em>点击选择</em>
                  </b>
                  <small>{formats}</small>
                </button>
                <div className="examples">
                  {Object.entries(actions).map(([k, v]) => (
                    <button key={k} onClick={() => useTemplate(v)}>
                      {k}
                      <ArrowUpRight />
                    </button>
                  ))}
                </div>
              </div>
            )}
            {docs.length > 0 && (
              <div className="sources">
                <div className="row">
                  <button onClick={() => collapse(!small)}>
                    <Files />
                    会话资料 · {docs.length}{" "}
                    <ChevronDown className={small ? "up" : ""} />
                  </button>
                  <small>全部自动加入上下文</small>
                  <span className="grow" />
                  {failed.length > 0 && !busy && (
                    <button className="retry" onClick={() => parse(chat)}>
                      <RotateCw />
                      继续解析
                    </button>
                  )}
                </div>
                {!small && (
                  <div className="gridfiles">
                    {docs.map((d) => (
                      <div
                        key={d.path}
                        className={"doc " + (d.error ? "bad" : "")}
                      >
                        <button
                          onClick={() => {
                            point({ part: 0, row: 1, quote: "" });
                            select(d.path);
                          }}
                          title={d.path}
                        >
                          <div className="fileicon">{fileIcon(d.name)}</div>
                          <span className="cut">
                            {d.name}
                            <small>{state(d)}</small>
                          </span>
                        </button>
                        <button
                          disabled={!!busy}
                          title="从会话移出"
                          onClick={() =>
                            remove(d).catch((e) => show(String(e)))
                          }
                        >
                          <X />
                        </button>
                      </div>
                    ))}
                  </div>
                )}
                {failed.length > 0 && !busy && (
                  <div className="error">
                    <TriangleAlert />
                    {failed.length} 份资料未完成解析，请查看文件并重试或移出。
                  </div>
                )}
                {!chat.turns.length && !busy && !failed.length && (
                  <div className="hint">
                    <Check />
                    已读取全部资料，点击文件可查看和导出原文。
                    {docs.some((d) => note(d)) ? "部分内容需核对。" : ""}
                  </div>
                )}
              </div>
            )}
            {chat.turns.map((t, i) => (
              <article key={i}>
                <div className="question">{t.q}</div>
                <div className="assistant">
                  <span className="mini">
                    <ScanText />
                  </span>
                  <b>DocLens</b>
                  <small title={t.files.join("、")}>
                    本轮资料 {t.files.length} 份
                  </small>
                </div>
                {t.error ? (
                  <div className="error">
                    {t.error}
                    <button
                      disabled={!!busy}
                      onClick={() =>
                        send(
                          t.q,
                          valid(t) ? t.manual : undefined,
                          valid(t) ? t.instruction : undefined,
                        )
                      }
                    >
                      <RotateCw />
                      重试
                    </button>
                    {t.error.includes("请确认口径") && (
                      <button onClick={() => input.current?.focus()}>
                        在输入框补充说明
                      </button>
                    )}
                  </div>
                ) : t.pending ? (
                  draft ? (
                    <div data-testid="draft" aria-busy="true">
                      <div className="hint">
                        {paused ? "已请求暂停" : "正在生成，内容尚未核对完成…"}
                      </div>
                      <div className="answer whitespace-pre-wrap">{draft}</div>
                    </div>
                  ) : (
                    <div className="hint">正在处理本轮要求…</div>
                  )
                ) : (
                  <>
                    <CompletedAnswer text={t.a} />
                    {t.stats && <Times stats={t.stats} />}
                    {valid(t) ? (
                      <>
                        {t.audit && (
                          <Results
                            report={t.audit}
                            session={chat.id}
                            jump={jump}
                            busy={!!busy}
                            edit={(v) => {
                              edit(v);
                              open("plan");
                            }}
                            save={deliver}
                          />
                        )}
                        {t.evidence && (
                          <References items={t.evidence} jump={jump} />
                        )}
                      </>
                    ) : t.audit || t.evidence ? (
                      <p className="warn">
                        附件已移出或版本已变化，旧证据与明细不可用。
                      </p>
                    ) : null}
                    {outputs(
                      t.a,
                      chat.title + "_" + (i + 1),
                      show,
                      undefined,
                      true,
                    )}
                  </>
                )}
              </article>
            ))}
            <div ref={end} />
          </div>
        </section>
        <div className="bottom">
          <div className="thread">
            {busy && (
              <div className="progress">
                <div className="row">
                  {paused ? <Pause /> : <LoaderCircle className="spin" />}
                  <b>{paused ? "已请求暂停" : prog.stage}</b>
                  <span className="cut">
                    {idx >= 0
                      ? idx +
                        1 +
                        "/" +
                        docs.length +
                        " · " +
                        docs[idx].name +
                        " · "
                      : ""}
                    {prog.detail}
                  </span>
                  <span className="grow" />
                  <small>
                    <Clock3 />
                    {elapsed}s
                  </small>
                  {prog.total > 0 && (
                    <small>
                      {prog.current} / {prog.total}
                    </small>
                  )}
                  {busy !== "测速" && busy !== "提前加载" && (
                    <button
                      onClick={async () => {
                        await invoke("control", { action: paused ? 0 : 1 });
                        pause(!paused);
                      }}
                      disabled={stop.current}
                      title="当前计算步骤结束后生效"
                    >
                      {paused ? <Play /> : <Pause />}
                      {paused ? "继续" : "暂停"}
                    </button>
                  )}
                  <button
                    onClick={() => {
                      stop.current = true;
                      setDraft("");
                      invoke("control", { action: 2 });
                      pause(false);
                      show("正在停止…");
                    }}
                  >
                    <Square />
                    停止
                  </button>
                </div>
                <progress
                  value={prog.total > 0 ? prog.current : undefined}
                  max={prog.total || 1}
                />
              </div>
            )}
            <div className="compose">
              <textarea
                ref={input}
                value={task}
                onChange={(e) => setTask(e.target.value)}
                onKeyDown={(e) => {
                  if (
                    e.key === "Enter" &&
                    !e.shiftKey &&
                    !e.nativeEvent.isComposing
                  ) {
                    e.preventDefault();
                    send();
                  }
                }}
                placeholder={
                  chat.turns.length
                    ? "继续追问，或添加新的文件…"
                    : "说说你想从资料中了解什么…"
                }
              />
              <div className="row">
                <button title="添加文件" disabled={!!busy} onClick={pick}>
                  <Paperclip />
                  添加文件
                </button>
                <button onClick={() => open("templates")}>
                  <BookOpen />
                  模板
                </button>
                <button disabled={!task.trim()} onClick={() => open("save")}>
                  <BookmarkPlus />
                  存为模板
                </button>
                <button
                  disabled={!!busy || !docs.length}
                  data-testid="memory"
                  title="本会话长期记忆和固定业务口径"
                  onClick={() => {
                    setMemoDraft(chat.memo ?? "");
                    setForget(false);
                    open("memory");
                  }}
                >
                  <History />
                  {chat.memo ? "口径已固定" : "会话记忆"}
                </button>
                <span className="grow" />
                {docs.some((d) =>
                  d.sections?.some((s) => s.kind === "表格"),
                ) ? (
                  <button
                    disabled={!!busy || !!failed.length}
                    onClick={() => {
                      edit(undefined);
                      open("plan");
                    }}
                  >
                    字段设置
                  </button>
                ) : (
                  <small>Shift + Enter 换行</small>
                )}
                <button
                  className="send"
                  disabled={!!busy || !task.trim() || !!failed.length}
                  title="发送"
                  onClick={() => send()}
                >
                  <ArrowUp size={20} />
                </button>
              </div>
            </div>
            <div className="foot">
              图片自动执行全量 OCR · 请对照原文复核重要结论
            </div>
          </div>
        </div>
      </main>
      {selected && (
        <Preview
          reindex={() => reindex(selected)}
          session={chat.id}
          target={target}
          doc={selected}
          close={() => {
            select("");
            point({ part: 0, row: 1, quote: "" });
          }}
          show={show}
        />
      )}
      {drag && (
        <div className="drag">
          <FolderOpen size={42} />
          松开以添加到当前会话
        </div>
      )}
      {modal === "plan" && (
        <Editor
          docs={docs}
          seed={seed}
          close={() => open("")}
          apply={(p, title) => {
            open("");
            void send(title + " · 手动设置", p);
          }}
        />
      )}
      {modal && modal !== "plan" && busy !== "测速" && (
        <div
          className="shade"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) open("");
          }}
        >
          <div className="dialog" role="dialog" aria-modal="true">
            <button className="close" title="关闭" onClick={() => open("")}>
              <X />
            </button>
            {modal === "model" ? (
              <>
                <h2>本地模型</h2>
                <p>Qwen3.6-35B-A3B · Q4_K_M</p>
                {model ? (
                  <>
                    <p>
                      模型文件已就绪。可在提问前提前加载，等待期间可编辑问题。
                    </p>
                    <Speed busy={!!busy} tune={tune} />
                  </>
                ) : (
                  <Installer refresh={refresh} />
                )}
                <small>
                  建议 32 GB 或以上内存。仅解析、OCR 与导出原文无需安装大模型。
                </small>
              </>
            ) : modal === "memory" ? (
              <>
                <h2>会话记忆</h2>
                <p className="text-sm">
                  仅在当前会话使用。保留近期完整问答，从较早记录中摘录业务条件和相关内容。移除或替换附件后，关联问答不再带入。
                </p>
                <label className="text-sm">
                  固定业务口径
                  <textarea
                    data-testid="memo"
                    className="mt-2 rounded-lg border border-slate-300 p-3"
                    style={{ height: 125 }}
                    maxLength={800}
                    value={memoDraft}
                    onChange={(e) => setMemoDraft(e.target.value)}
                    placeholder="例如，金额按含税人民币列示，排除关联方交易。"
                  />
                </label>
                <small>
                  可选，最多 800
                  字。适用于后续提问，本轮明确要求优先。更换附件时请复核固定口径。
                </small>
                <label className="row mt-4 text-sm">
                  <input
                    data-testid="forget"
                    style={{ width: "auto" }}
                    type="checkbox"
                    checked={forget}
                    onChange={(e) => setForget(e.target.checked)}
                  />
                  不再带入之前的问答与计算计划
                </label>
                <small>
                  已保存的历史仍可查看。要清除固定口径，请同时清空上方内容。
                </small>
                <div className="row mt-4">
                  <button
                    className="primary"
                    data-testid="save-memory"
                    disabled={!!busy}
                    onClick={saveMemory}
                  >
                    保存
                  </button>
                  <button disabled={!!busy} onClick={() => open("")}>
                    取消
                  </button>
                </div>
              </>
            ) : modal === "save" ? (
              <>
                <h2>保存为业务模板</h2>
                <input
                  placeholder="模板名称"
                  autoFocus
                  maxLength={50}
                  value={title}
                  onChange={(e) => setTitle(e.target.value)}
                />
                <button
                  className="primary"
                  disabled={!title.trim() || title.trim() in all}
                  onClick={() => store({ ...templates, [title.trim()]: task })}
                >
                  {title.trim() in all ? "名称已存在" : "保存"}
                </button>
              </>
            ) : modal === "templates" ? (
              <>
                <h2>业务模板</h2>
                <p>选择后可修改要求，再发送给助手。</p>
                <div className="library">
                  {Object.entries(all).map(([k, v]) => (
                    <div className="row" key={k}>
                      <button onClick={() => useTemplate(v)}>
                        <b>{k}</b>
                        <small>{v}</small>
                      </button>
                      {templates[k] && (
                        <button
                          title="删除此模板"
                          onClick={() => {
                            ask(k);
                            open("remove");
                          }}
                        >
                          <Trash2 />
                        </button>
                      )}
                    </div>
                  ))}
                </div>
              </>
            ) : modal === "delete" ? (
              <>
                <h2>删除会话？</h2>
                <p>将移除会话记录，原文件及共享解析缓存会保留。</p>
                <button
                  className="primary"
                  onClick={async () => {
                    await hist("delete", deleted);
                    if (chat.id === deleted) reset();
                    open("");
                    list();
                  }}
                >
                  确认删除
                </button>
              </>
            ) : (
              <>
                <h2>删除模板「{deleted}」？</h2>
                <button
                  className="primary"
                  onClick={() => {
                    const next = { ...templates };
                    delete next[deleted];
                    store(next);
                  }}
                >
                  确认删除
                </button>
              </>
            )}
          </div>
        </div>
      )}
      {notice && (
        <div className="toast" role="status">
          {notice}
        </div>
      )}
    </div>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
