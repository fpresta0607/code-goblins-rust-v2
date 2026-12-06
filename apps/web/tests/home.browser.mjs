// Run after npm run build. Network responses are explicit fixtures; this proves
// Home's wiring and session isolation, not live provider or Herdr behavior.
import assert from "node:assert/strict";
import { readFile, mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium } from "@playwright/test";

const root=path.resolve(import.meta.dirname,"../dist");
const origin="http://127.0.0.1:49000";
const memory=1024**3;
const requests=[];
const sessions=["alpha","beta"].map((id)=>({
  id,cwd:"/projects/example",core_id:"fixture-core",address:`terminal-${id}`,launch_state:"running",
  resources:{memory_bytes:2*memory,cpu_slots:1,disk_bytes:256*1024**2,max_processes:512,enforcement:"admission_only"},
  priority:0,queue_reasons:[],terminal:{reason:null},verification:"not_run",reservation_held:true,last_error:null,
  unresolved_operations:[],created_at_ms:0,updated_at_ms:0,
}));
const overview={
  snapshot:{measured_at_ms:Date.now(),total_memory_bytes:16*memory,available_memory_bytes:10*memory,logical_cpus:8,cpu_usage_percent:12,disk_available_bytes:120*memory,disk_path:"/state",measurement_scope:"linux_container",notes:[]},
  policy:{max_concurrent_jobs:4},budget:{host_memory_reserve_bytes:4*memory,memory_budget_bytes:12*memory,memory_reserved_bytes:4*memory,memory_available_for_jobs_bytes:8*memory,cpu_slot_budget:8,cpu_slots_reserved:2,disk_reserved_bytes:512*1024**2},
  active_jobs:2,queued_jobs:0,enforcement:{available:false,backend:null,reason:"No delegated hard-limit boundary is available."},
};
const workflows=[{id:"release-plan",title:"Release plan",state:"waiting_approval",verification:"not_run",nodes:[{id:"review",depends_on:[],session_id:null,state:"awaiting_approval",exit_code:null,last_error:null,approval_message:"Continue with the reviewed changes?"}]}];
const browser=await chromium.launch({headless:true});
try {
  const page=await browser.newPage({viewport:{width:1440,height:1000}});
  const errors=[];
  page.on("pageerror",(error)=>errors.push(error.message));
  await page.route(`${origin}/**`,async(route)=>{
    const request=route.request();const url=new URL(request.url());
    if(url.pathname.startsWith("/v2/")) {
      assert.equal(request.headers()["x-goblins-token"],"browser-test-token");
      assert.ok(!url.search.includes("token"));
      if(request.method()==="POST")requests.push({path:url.pathname,body:request.postDataJSON()});
      let value;
      if(url.pathname==="/v2/sessions"&&request.method()==="GET")value={sessions};
      else if(url.pathname==="/v2/resources")value=overview;
      else if(url.pathname==="/v2/workflows")value={workflows};
      else if(url.pathname.endsWith("/read"))value={text:`Output from ${url.pathname.split("/")[3]}`,complete:true,how:"history"};
      else if(url.pathname.endsWith("/send"))value={status:"idle",turn:1,started:true};
      else if(url.pathname.endsWith("/acknowledge")){sessions[0].unresolved_operations=[];value={session:sessions[0]};}
      else if(url.pathname.endsWith("/approve")){workflows[0].nodes[0].state="approved";workflows[0].state="succeeded";value={workflow:workflows[0]};}
      else if(url.pathname==="/v2/sessions"&&request.method()==="POST"){
        const body=request.postDataJSON();const session={...sessions[0],...body,core_id:null,address:null,launch_state:"queued",reservation_held:false};sessions.push(session);overview.queued_jobs+=1;value={session};
      } else throw new Error(`Unexpected fixture route: ${request.method()} ${url.pathname}`);
      await route.fulfill({json:value});return;
    }
    const relative=url.pathname==="/"?"index.html":url.pathname.slice(1);
    let content=await readFile(path.join(root,relative));
    if(relative==="index.html")content=Buffer.from(content.toString().replace("</head>",'<meta name="goblins-instance" content="browser-test-token"></head>'));
    const type=relative.endsWith(".html")?"text/html":relative.endsWith(".js")?"text/javascript":"text/css";
    await route.fulfill({body:content,contentType:type});
  });
  await page.goto(`${origin}/`);
  await page.getByRole("status").filter({hasText:"Connected"}).waitFor();
  if(process.env.GOBLINS_SCREENSHOT_DIR){await mkdir(process.env.GOBLINS_SCREENSHOT_DIR,{recursive:true});await page.screenshot({path:path.join(process.env.GOBLINS_SCREENSHOT_DIR,"goblins-home-start.png"),fullPage:true});}
  await page.getByRole("button",{name:"Shell",exact:true}).click();
  assert.equal(await page.getByLabel("Program",{exact:true}).inputValue(),"bash");
  await page.getByLabel("Project directory").fill("/projects/example");
  await page.getByLabel("Session name").fill("queued-from-home");
  await page.getByRole("button",{name:"Queue session",exact:true}).click();
  await page.getByText("queued-from-home is queued",{exact:false}).waitFor();
  assert.deepEqual(requests.find((r)=>r.path==="/v2/sessions").body.argv,["bash"]);
  const queue=page.getByRole("region",{name:"Queue & sessions",exact:true});
  await queue.getByRole("button").filter({hasText:"alpha"}).click();
  const alpha=page.getByRole("region",{name:"alpha",exact:true});
  await alpha.getByLabel("Send to session").fill("alpha draft");
  await queue.getByRole("button").filter({hasText:"beta"}).click();
  const beta=page.getByRole("region",{name:"beta",exact:true});
  await beta.getByLabel("Send to session").fill("beta draft");
  assert.equal(await alpha.getByLabel("Send to session").inputValue(),"alpha draft");
  await alpha.getByRole("button",{name:"Maximize alpha",exact:true}).click();
  await page.keyboard.press("Escape");
  assert.equal(await beta.getByLabel("Send to session").inputValue(),"beta draft");
  await alpha.getByRole("button",{name:"Close alpha view",exact:true}).click();
  assert.equal(requests.filter((r)=>r.path.endsWith("/kill")).length,0);
  await queue.getByRole("button").filter({hasText:"alpha"}).click();
  assert.equal(await alpha.getByLabel("Send to session").inputValue(),"alpha draft");
  await beta.getByRole("button",{name:"Send",exact:true}).click();
  await page.getByText("Text submitted.",{exact:false}).waitFor();
  const sends=requests.filter((r)=>r.path.endsWith("/send"));
  assert.equal(sends.length,1);assert.equal(sends[0].path,"/v2/sessions/beta/send");assert.equal(sends[0].body.text,"beta draft");assert.ok(sends[0].body.operation_id);
  sessions[0].unresolved_operations=[{operation_id:"uncertain-control",kind:"send",state:"uncertain"}];
  await page.getByRole("button",{name:"Refresh connection",exact:true}).click();
  await alpha.getByRole("alert").filter({hasText:"uncertain outcome"}).waitFor();
  assert.equal(await alpha.getByRole("button",{name:"Send",exact:true}).isDisabled(),true);
  page.once("dialog",(dialog)=>{assert.match(dialog.message(),/unknown outcome/);void dialog.dismiss();});
  await alpha.getByRole("button",{name:"Acknowledge after inspection",exact:true}).click();
  assert.equal(requests.filter((r)=>r.path.endsWith("/acknowledge")).length,0);
  page.once("dialog",(dialog)=>{void dialog.accept();});
  await alpha.getByRole("button",{name:"Acknowledge after inspection",exact:true}).click();
  await page.getByText("Acknowledgment recorded.",{exact:false}).waitFor();
  assert.equal(requests.filter((r)=>r.path.endsWith("/acknowledge")).length,1);
  assert.equal(requests.filter((r)=>r.path.endsWith("/send")).length,1,"Acknowledgment must never replay the uncertain send");
  await page.getByRole("button",{name:"Add a view",exact:true}).click();
  await page.getByRole("menuitem",{name:"Workflows",exact:true}).click();
  assert.equal(await page.locator(".home-panels > .home-panel").count(),5,"Opening new views must not silently discard existing tiles");
  const workflow=page.getByRole("region",{name:"Workflows",exact:true});
  await workflow.getByRole("button",{name:"Approve",exact:true}).click();
  await workflow.getByText("Steps finished",{exact:true}).waitFor();
  assert.equal(requests.filter((r)=>r.path.endsWith("/approve")).length,1);
  assert.ok((await workflow.innerText()).includes("Verification: not run"));
  if(process.env.GOBLINS_SCREENSHOT_DIR){await mkdir(process.env.GOBLINS_SCREENSHOT_DIR,{recursive:true});await page.screenshot({path:path.join(process.env.GOBLINS_SCREENSHOT_DIR,"goblins-home-desktop.png"),fullPage:true});}
  await page.setViewportSize({width:390,height:844});
  await page.getByRole("heading",{name:"Make room for the next idea."}).waitFor();
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true,"Home should not overflow horizontally on mobile");
  if(process.env.GOBLINS_SCREENSHOT_DIR)await page.screenshot({path:path.join(process.env.GOBLINS_SCREENSHOT_DIR,"goblins-home-mobile.png"),fullPage:true});
  assert.deepEqual(errors,[]);
  console.log("Home browser check passed: queue submission, independent session drafts, close/detach, exact input routing, unresolved-action warning, explicit acknowledgment without replay, five retained views, workflow approval, and mobile layout.");
} finally {await browser.close();}
