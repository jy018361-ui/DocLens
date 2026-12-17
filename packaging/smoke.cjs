// Run after npm run build. In-memory IPC replaces the native file chooser and model.
const { JSDOM } = require("jsdom");
const fs = require("node:fs");
const assert = require("node:assert/strict");
const w = new JSDOM('<div id="root"></div>', {runScripts:"outside-only",url:"http://tauri.localhost/",pretendToBeVisual:true}).window;
w.HTMLElement.prototype.scrollIntoView = () => {};
const wait = (ms=45)=>new Promise(resolve=>setTimeout(resolve,ms));
const q = s=>w.document.querySelector(s);
const click = async s=>{assert(q(s)&&!q(s).disabled,s);q(s).click();await wait()};
let delivered, auditMode=false;
let installed=false, deny=false, clipboard="",tuned=false,batched=false;
Object.defineProperty(w.navigator,"clipboard",{value:{writeText:async t=>{clipboard=t}}});
let loaded=false, cleared=0;
const opts={window:"64K",residency:"smart",q8:false,skip_warmup:true,stream:true,ngram:false,performance:false};
let finishPreview,fast=4;
const probes=[], installs=[],updates=[];
const calls=[], chats=new Map(), listeners={}, callbacks=[], controls=[];
let paths=["D:/合同.png","D:/流水.xlsx"], version=0, slow=true;
const part = name => auditMode?[{text:"编号\t金额\n001\t20",kind:"表格",label:"Sheet1",warning:"",index:{rows:101,row:4,col:2}}]:[{text:"原文 "+name, kind:"OCR",label:"第 1 页",warning:""}];
w.__TAURI_INTERNALS__={
  metadata:{currentWebview:{label:"main"},currentWindow:{label:"main"}},
  transformCallback(cb){return callbacks.push(cb)-1},
  async invoke(cmd,p){
    switch(cmd){
      case "plugin:event|listen":listeners[p.event]=callbacks[p.handler];return p.handler;
      case "software_update":{
        updates.push(p.action);
        const ready=p.action==="check"&&updates.includes("github");
        return {version:"0.4.3",ready,source:p.action==="off"?"":p.action==="folder"?"D:/shared":"github",message:ready?"更新已就绪":"已是最新版本"}
      }
      case "startup_times":return {version:"0.4.0",stages:[["进程入口",0],["可交互",300]]};
      case "results":return p.source?{rows:[["表1 · 第 5 行","001",1,1,2,0]],count:1}:{rows:[[1,["001","20"]]],count:41};
      case "inspect_source":return {rows:[[5,[["B","001","S"]]]],count:101};
      case "deliver":delivered=p;return {sheets:1,ms:90};
      case "model_status":return installed;
      case "clear_context":cleared++;return;
      case "performance":
        if(p.action==="window"||p.action==="residency")opts[p.action]=p[p.action];
        if(p.action==="q8")opts.q8=!opts.q8;
        if(p.action==="tune"){tuned=true;await wait(70)}
        if(p.action==="batch"){batched=true;await wait(70)}
        if(p.action==="cores")opts.performance=!opts.performance;
        if(p.action==="stream"||p.action==="ngram")opts[p.action]=!opts[p.action];
        if(p.action==="warmup")opts.skip_warmup=!opts.skip_warmup;
        if(p.action==="preload"){assert(p.session);loaded=true}
        return {loaded,preload_s:3.1,options:{...opts},fast_threads:fast,profile:{warm:true,generation:4,prompt:tuned?8:4,ubatch:batched?256:512,batches:batched?[{size:512,prompt:40},{size:256,prompt:45},{size:128,prompt:37}]:[],scores:tuned?[{threads:4,generation:25,prompt:36},{threads:8,generation:23,prompt:41}]:[]}};
      case "model_progress":return [16777216,20542732576,false,false,null];
      case "test_source":probes.push(p.source); if(deny) throw "测试文件头部 · 下载入口 www.modelscope.cn · HTTP 403。请求被拒。"; if(p.source==="huggingface") throw "无法连接"; return;
      case "install_model":installs.push(p);installed=true;return;
      case "pick":return paths;
      case "control":controls.push(p.action);return;
      case "history":
        if(p.action==="list")return Array.from(chats.values());
        if(p.action==="save")chats.set(p.id,structuredClone(p.body));
        if(p.action==="delete")chats.delete(p.id);
        if(p.action==="read")return structuredClone(chats.get(p.id));
        return;
      case "recognize":{
        if(p.path.endsWith(".bad"))throw new Error("格式无法解析");
        const name=p.path.split("/").pop();
        listeners["work-progress"]({payload:{stage:"全量 OCR",current:1,total:2,detail:"第 2 页"}});
        if(slow)await new Promise(r=>{slow=r});
        return {name,key:name+version,sections:part(name)};
      }
      case "read_source":return {sections:part(p.name)};
      case "analyze":
        calls.push(p);
        if(auditMode)return {answer:"命中 41 条",audit:{id:"job1",headers:["编号","金额"],scope:[["1.1",101,100]],total:41,exceptions:1,plan:p.manual,reasons:{},matched:{},totals:{},omitted:[]}};
        if(calls.length===1 || p.task==="取消预览"){
          listeners["answer-preview"]({payload:{id:p.requestId,text:"临时回答"}});
          listeners["answer-preview"]({payload:{id:"previous",text:"其他会话"}});
          await new Promise(r=>{finishPreview=r});
        }
        return {answer:"**已核对**\n\n|金额|编号|\n|---|---|\n|120|甲|",stats:{window:65536,input:3500,cached:2500,count_hits:2,pinned:true,recent:3,earlier:4,omitted:1,stream:true,performance:opts.performance,ngram:opts.ngram,segments:6,summaries:6,reused:2,ubatch:256,output_tokens:20,load_s:0,warm:true,batch:8,threads:4,rates:{draft:32,accepted:8,prompt_tokens:80,prompt_s:2,generation_tokens:100,generation_s:4}}};
      default:throw new Error(cmd);
    }
  }
};
const input=async (s,selector="textarea")=>{const el=q(selector);Object.getOwnPropertyDescriptor(w.HTMLTextAreaElement.prototype,"value").set.call(el,s);el.dispatchEvent(new w.Event("input",{bubbles:true}));await wait()};
const send=async s=>{await input(s);await click(".send")};
const remove='button[title="从会话移出"]';
async function test(){
  const file=fs.readdirSync("dist/assets").find(n=>/^index-.*\.js$/.test(n));
  w.eval(fs.readFileSync("dist/assets/"+file,"utf8"));
  await wait(180);
  await click('button[title="检查更新"]');
  assert(q(".dialog").textContent.includes("GitHub Releases"));
  await click('[data-testid="offline-update"]');
  assert(q(".dialog").textContent.includes("D:/shared"));
  await click(".dialog .primary");
  assert(q(".dialog").textContent.includes("已是最新版本"));
  await click(".dialog .close");
  await click('button[title="检查更新"]');
  assert(q(".dialog .primary").textContent.includes("重启并安装"));
  assert.deepEqual(updates,["startup","check","folder","github","check"]);
  await click(".dialog .close");
  console.log("PASS: GitHub default, manual check, offline fallback, source switch and restart offer");
  await click(".engine");
  assert.equal(q("#model-source").value,"gitcode");
  assert(q('fieldset [aria-pressed="true"]').textContent.includes("4 路"));
  await click('fieldset button:last-child');
  assert(q('fieldset [aria-pressed="true"]').textContent.includes("单连接"));
  await click('fieldset button:first-of-type');
  assert.equal(probes.length,0);
  assert(q(".dialog .primary").textContent.includes("继续下载"));
  await click('[data-testid="test-source"]');
  assert(q(".dialog").textContent.includes("已读到模型首尾分段"));
  const changeSource=async s=>{q("#model-source").value=s;q("#model-source").dispatchEvent(new w.Event("change",{bubbles:true}));await wait()};
  await changeSource("atomgit");
  await click('[data-testid="test-source"]');
  assert(q(".dialog").textContent.includes("已读到模型首尾分段"));
  await changeSource("huggingface");
  await click('[data-testid="test-source"]');
  assert(q(".error").textContent.includes("无法连接"));
  await changeSource("modelscope");
  assert(!q(".error"));
  deny=true;
  await click('[data-testid="test-source"]');
  assert(q(".dialog .primary").textContent.includes("导入 GGUF"));
  await click('[data-testid="copy-it"]');
  assert(clipboard.includes("测试文件头部") && clipboard.includes("HTTP 403") && clipboard.includes("20542732575") && clipboard.includes("f4ffe03c"));
  assert.equal(installs.length,0);
  deny=false;
  await changeSource("gitcode");
  await click('[data-testid="test-source"]');
  assert(!q('[data-testid="copy-it"]'));
  assert.deepEqual(probes,["gitcode","atomgit","huggingface","modelscope","gitcode"]);
  console.log("PASS: blocked connection offers offline import and user-controlled diagnostics");
  await click(".dialog .primary");
  assert.equal(installs.length,1);
  assert.equal(installs[0].source,"gitcode");assert.equal(installs[0].lanes,4);
  assert.equal(installs[0].local,false);
  assert(q(".dialog").textContent.includes("已就绪"));
  assert(q('[data-testid="stream"]').checked && !q('[data-testid="ngram"]').checked);
  const change=async(key,val)=>{
    const el=q('[data-testid="'+key+'"]');
    el.value=val;el.dispatchEvent(new w.Event("change",{bubbles:true}));await wait();
    assert.equal(opts[key],val);
  };
  assert.equal(q('[data-testid="window"]').value,"64K");
  for(const v of ["128K","256K","64K"])await change("window",v);
  for(const v of ["always","timed","smart"])await change("residency",v);
  await click('[data-testid="q8"]');assert(opts.q8);await click('[data-testid="q8"]');
  assert(q('[data-testid="warmup"]').checked);
  await click('[data-testid="warmup"]');
  assert(!q('[data-testid="warmup"]').checked);
  await click('[data-testid="warmup"]');
  await click('[data-testid="stream"]');
  assert(!q('[data-testid="stream"]').checked);
  await click('[data-testid="stream"]');
  await click('[data-testid="ngram"]');
  await click('[data-testid="cores"]');
  assert(q('[data-testid="cores"]').checked && q('[data-testid="ngram"]').checked);
  await click('[data-testid="cores"]');
  fast=0;
  await click('[data-testid="tune"]');
  await wait(160);
  assert(q('[data-testid="cores"]').disabled);
  assert(tuned&&q(".dialog table").textContent.includes("41.0"));
  assert(q(".dialog").textContent.includes("读入 8 线程"));
  await click('[data-testid="batch"]');
  await wait(160);
  assert(batched&&q(".dialog").textContent.includes("256（当前）"));
  assert(q(".dialog").textContent.includes("45.0"));
  await click('[data-testid="preload"]');
  await wait(80);
  assert(loaded && !q(".dialog") && w.document.body.textContent.includes("3.1 秒"));
  console.log("PASS: default GitCode / 4 lanes, AtomGit, explicit testing, source change, error recovery, resume, install");
  await click(".drop");
  assert(q(".progress").textContent.includes("第 2 页"));
  assert.equal(q("progress").value,1);
  await click(".progress button");
  await click(".progress button");
  assert.deepEqual(controls,[0,0,0,0,1,0]); // thread test, batch test, preload, parse, pause, resume
  slow();slow=false;await wait(100);
  await click(".doc button");
  assert(q(".source").textContent.includes("合同.png"));
  await click(".preview button");
  await send("核对所有资料");
  assert(calls[0].requestId && q('[data-testid="draft"]').textContent.includes("临时回答"));
  assert(!q("article").textContent.includes("其他会话"));
  assert(!q("article .output"));
  assert(!JSON.stringify([...chats.values()]).includes("临时回答"));
  finishPreview();await wait(120);
  listeners["answer-preview"]({payload:{id:calls[0].requestId,text:"迟到的内容"}});
  await wait();
  assert(!q('[data-testid="draft"]')&&!q("article").textContent.includes("迟到的内容"));
  assert(q("details summary").textContent.includes("首段文字"));
  assert(q("details").textContent.includes("N-gram"));
  assert(q("details").textContent.includes("采纳 8 token（25.0%）"));
  console.log("PASS: decoding and core settings, live text, scoped preview, final-only persistence");
  assert.equal(calls[0].sources.length,2);
  assert(calls[0].session&&q("details summary").textContent.includes("25.0 token/s"));
  assert(q("details").textContent.includes("整轮"));
  assert(q("details").textContent.includes("中间摘要 6 份，其中复用 2 份"));
  console.log("PASS: benchmark settings, selected thread counts, per-turn timing");
  assert(q(".answer table"));
  assert(q("details progress").value===3500 && q("details progress").max===65536);
  assert(q("details").textContent.includes("历史摘录 4 轮"));
  await click('[data-testid="memory"]');
  await input("按含税口径",'[data-testid="memo"]');
  await click('[data-testid="save-memory"]');
  assert.equal(chats.get(calls[0].session).memo,"按含税口径");
  await click(".new");
  assert(!q(".doc"));
  await click("nav .item button");
  assert(q(".answer table"));
  await click('[data-testid="memory"]');
  assert.equal(q('[data-testid="memo"]').value,"按含税口径");
  await click(".dialog .close");
  paths=["D:/票据.csv"];
  await click('button[title="添加文件"]');
  await send("补充核对");
  assert.equal(calls[1].sources.length,3);
  assert(!("past" in calls[1]) && cleared>=2 && loaded);
  await click(remove);
  version++;
  paths=["D:/合同.png"];
  await click('button[title="添加文件"]');
  await send("查看新版");
  assert.equal(calls[2].sources.length,3);
  assert(!("past" in calls[2]) && cleared>=3 && loaded);
  assert.equal(calls[2].sources[2][1],"合同.png1");
  await send("取消预览");
  assert(q('[data-testid="draft"]'));
  await click(".progress button:last-child");
  finishPreview(); await wait(100);
  assert(!q('[data-testid="draft"]'));
  assert(q("article:last-of-type .error").textContent.includes("已取消分析"));
  assert(!JSON.stringify([...chats.values()]).includes("临时回答"));
  console.log("PASS: cancelled preview cannot become a completed turn");
  paths=["D:/错误.bad"];
  await click('button[title="添加文件"]');
  await input("未完整时禁止发送");
  assert(q(".send").disabled);
  assert(q(".doc.bad"));
  console.log("PASS: OCR progress, pause/resume, preview, Markdown, restore, add/remove/replace, failed attachment guard");
  await click(".new");auditMode=true;paths=["D:/表格.xlsx"];await click('button[title="添加文件"]');
  const fields=Array.from(w.document.querySelectorAll("button")).find(b=>b.textContent==="字段设置");
  assert(fields);fields.click();await wait();
  const select=q(".editor select");select.value="rows";select.dispatchEvent(new w.Event("change",{bubbles:true}));await wait();
  await click(".editor .green");await wait(250);
  assert.equal(calls.at(-1).manual.op,"rows");assert(q(".ledger table").textContent.includes("001"));
  await click('.ledger button[title="回查原始记录"]');await click('.reference div:nth-child(2) button');await wait(150);
  assert(q(".preview").textContent.includes("B5"));await click(".preview button");
  await click(".ledger .green");assert.equal(delivered.id,"job1");
  await send("只看本季度");assert.equal(calls.at(-1).parent,"job1");
  await click('[data-testid="memory"]');
  await click('[data-testid="forget"]');
  await click('[data-testid="save-memory"]');
  await send("重新开始本轮");assert(!calls.at(-1).parent);
  assert.equal(chats.get(calls.at(-1).session).memoryFrom,2);
  console.log("PASS: window, KV precision, residency, memory scope/reset, usage and cache counters");
  await click(remove);assert(!q(".ledger"));
  console.log("PASS: field mapping, result paging, source coordinates, export, follow-up and attachment revocation");
}
test().catch(e=>{console.error(e);process.exitCode=1}).finally(()=>w.close());

