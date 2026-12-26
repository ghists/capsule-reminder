import test from "node:test";
import {createServer} from "node:http";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import {launch,until} from "./isolated.mjs";

const task=(id,ms)=>({id,title:id,schedule:{type:"once",run_at:new Date(Date.now()+ms).toISOString()},actions:[{type:"notify",message:id,sound:false}]});

test("强制退出后恢复未确认提醒，确认后不再出现",async ()=>{
  const first=await launch({tasks:[task("待确认",0)]});
  try {
    await until(()=>first.run('document.querySelector("#capsule").dataset.state==="alert"'),"显示提醒");
    const pending=JSON.parse(fs.readFileSync(path.join(first.dir,"cache","missed_digest.json"),"utf8"));
    assert.equal(pending.length,1);
    assert(["awaiting_ack","afk_unread"].includes(pending[0].reason_kind));
    if(pending[0].reason_kind==="awaiting_ack") assert.deepEqual(await first.invoke("list_missed_digest"),[]);
  } finally {await first.close({preserve:true});}
  const next=await launch({root:first.dir});
  try {
    const items=await next.invoke("list_missed_digest");
    assert.equal(items.length,1);
    assert.equal(items[0].reason_kind,"unconfirmed");
    await next.invoke("run_missed_digest_now",{taskId:"待确认"});
    await until(()=>next.run('document.querySelector("#capsule").dataset.state==="alert"'),"再次提醒");
    await next.run('document.querySelector("#btn-alert-dismiss").click()');
    await until(()=>next.run('document.querySelector("#capsule").dataset.state==="idle"'),"确认关闭");
    assert.deepEqual(JSON.parse(fs.readFileSync(path.join(next.dir,"cache","missed_digest.json"),"utf8")),[]);
  } finally {await next.close();}
});

test("每日快照裁剪、坏快照拒绝、回滚前保护与撤销",async ()=>{
  const app=await launch({tasks:[task("当前",3600000)],setup:dir=>{
    const d=path.join(dir,"backups");
    fs.mkdirSync(d);
    for(let n=1;n<=9;n++) fs.writeFileSync(path.join(d,"tasks-2025-01-0"+n+".json"),JSON.stringify([task("旧版"+n,7200000)]));
  }});
  try {
    const dir=path.join(app.dir,"backups");
    const files=fs.readdirSync(dir).filter(f=>/^tasks-/.test(f)).sort();
    assert.equal(files.length,7);
    assert.equal(files[0],"tasks-2025-01-04.json");
    fs.writeFileSync(path.join(dir,files[0]),"{");
    await assert.rejects(app.invoke("restore_task_snapshot",{name:files[0]}),/解析/);
    assert.equal((await app.invoke("list_tasks"))[0].id,"当前");
    await assert.rejects(app.invoke("restore_task_snapshot",{name:"../tasks.json"}));
    const protect=path.join(dir,"before-restore.json");
    fs.mkdirSync(protect);
    await assert.rejects(app.invoke("restore_task_snapshot",{name:files[1]}));
    assert.equal((await app.invoke("list_tasks"))[0].id,"当前");
    fs.rmdirSync(protect);
    await app.invoke("restore_task_snapshot",{name:files[1]});
    assert.equal((await app.invoke("list_tasks"))[0].id,"旧版5");
    assert.equal(JSON.parse(fs.readFileSync(protect,"utf8"))[0].id,"当前");
    await app.invoke("restore_task_snapshot",{name:"before-restore.json"});
    assert.equal((await app.invoke("list_tasks"))[0].id,"当前");
    await app.invoke("open_settings_window",{tab:"storage"});
    const settings=await app.attach(u=>u.includes("settings.html"));
    await until(()=>settings.run('document.querySelector("#task-snapshots")?.options.length===8'),"备份列表");
    await settings.run('document.querySelector("#task-snapshots").value="tasks-2025-01-06.json";document.querySelector("#restore-snapshot").click()');
    await until(async ()=>(await app.invoke("list_tasks"))[0].id==="旧版6","设置页一键回滚");
  } finally {await app.close();}
});

test("五项自检及损坏任务文件的可见错误",async ()=>{
  const app=await launch();
  try {
    await app.invoke("open_settings_window",{tab:"about"});
    const page=await app.attach(u=>u.includes("settings.html"));
    // HTML 先于模块事件绑定加载，等诊断面板完成初始化再操作可见按钮。
    await until(()=>page.run('document.querySelector("#about-version-pill")?.textContent.startsWith("v1.") && document.querySelector("#btn-reminder-check").getBoundingClientRect().width>0'),"自检入口就绪",5000);
    await page.run('document.querySelector("#btn-reminder-check").click()');
    await until(()=>page.run('document.querySelectorAll("#reminder-checks > div").length===5'),"五项结果");
    const checks=await app.invoke("run_reminder_checks");
    assert.equal(checks.length,5);
    for(const n of [0,1,4]) assert.equal(checks[n].status,"正常",JSON.stringify(checks));
    const tasks=path.join(app.dir,"tasks.json");
    fs.writeFileSync(tasks,"{");
    const broken=await app.invoke("run_reminder_checks");
    assert.equal(broken[1].status,"异常");
    assert.equal(fs.readFileSync(tasks,"utf8"),"{");
  } finally {await app.close();}
});

test("单对象无损迁移、八路独立计时、拒绝第九路",async ()=>{
  const old={title:"旧计时",total_secs:900,remaining_secs:800,status:"paused",completed_pomodoros:3};
  const app=await launch({setup:dir=>{
    fs.mkdirSync(path.join(dir,"cache"));
    fs.writeFileSync(path.join(dir,"cache","countdown.json"),JSON.stringify(old));
  }});
  try {
    const migrated=JSON.parse(fs.readFileSync(path.join(app.dir,"cache","countdown.json"),"utf8"));
    assert(Array.isArray(migrated));
    for(const key of Object.keys(old)) assert.equal(migrated[0][key],old[key]);
    const pomo=await app.invoke("start_task_pomodoro",{focusSecs:500,breakSecs:100,title:"循环"});
    for(let i=0;i<6;i++) await app.invoke("start_countdown",{title:"测试"+i,durationSecs:100+i});
    await assert.rejects(app.invoke("start_countdown",{durationSecs:60}),/8/);
    const list=await app.invoke("list_countdowns");
    assert.equal(new Set(list.map(t=>t.id)).size,8);
    assert(list.filter(t=>t.id!==migrated[0].id).every(t=>t.completed_pomodoros===0));
    await app.run('window.__TAURI__.event.emitTo("main","capsule://open-countdown",{})');
    await until(()=>app.run('document.querySelector("#cd-picker")?.options.length===8'),"计时器选择器");
    await app.run(`const picker=document.querySelector("#cd-picker");picker.value="${pomo.id}";picker.dispatchEvent(new Event("change"))`);
    await until(()=>app.run('document.querySelector("#cd-title").textContent==="循环"'),"切换番茄钟");
    await app.run('document.querySelector("#btn-cd-primary").click()');
    await until(async ()=>(await app.invoke("list_countdowns")).find(t=>t.id===pomo.id).status==="paused","独立暂停");
    const after=await app.invoke("list_countdowns");
    assert.equal(after.filter(t=>t.status==="running").length,6);
    assert.equal(after.find(t=>t.id===migrated[0].id).remaining_secs,800);
  } finally {await app.close();}
});

test("任务文件只读时延后失败仍显示原弹窗，解除只读后可重试",async ()=>{
  const app=await launch({tasks:[task("写盘故障",0)]});
  const file=path.join(app.dir,"tasks.json");
  try {
    await until(()=>app.run('document.querySelector("#capsule").dataset.state==="alert"'),"出现待延后提醒");
    const before=fs.readFileSync(file,"utf8");
    fs.chmodSync(file,0o444);
    try {
      await app.run('document.querySelector("#btn-alert-snooze").click()');
      await until(()=>app.run('!document.querySelector("#alert-launch-log").hidden && document.querySelector("#alert-launch-log").textContent.includes("失败")'),"内联错误",4000);
      assert.equal(await app.run('document.querySelector("#capsule").dataset.state'),"alert");
      assert.equal(await app.run('document.querySelector("#alert-title").textContent'),"写盘故障");
      assert.equal(fs.readFileSync(file,"utf8"),before);
    } finally {fs.chmodSync(file,0o600);}
    await app.run('document.querySelector("#btn-alert-snooze").click()');
    await until(()=>app.run('document.querySelector("#capsule").dataset.state==="idle"'),"成功延后");
    assert(Date.parse(JSON.parse(fs.readFileSync(file,"utf8"))[0].state.snooze_until)>Date.now());
    assert.deepEqual(JSON.parse(fs.readFileSync(path.join(app.dir,"cache","missed_digest.json"),"utf8")),[]);
  } finally {await app.close();}
});

test("八个同时到期的计时器全部保留原标题并按免打扰策略补报",async ()=>{
  const time=d=>new Date(Date.now()+d).toTimeString().slice(0,5);
  const entries=Array.from({length:8},(_,i)=>({
    id:"id"+i,title:"并发"+i,total_secs:60,remaining_secs:1,status:"running",end_at:new Date().toISOString()
  }));
  const app=await launch({notify:{quiet_hours_enabled:true,quiet_hours_start:time(-3600000),quiet_hours_end:time(3600000)},setup:dir=>{
    fs.mkdirSync(path.join(dir,"cache"));
    fs.writeFileSync(path.join(dir,"cache","countdown.json"),JSON.stringify(entries));
  }});
  try {
    await until(async ()=>(await app.invoke("list_missed_digest")).length===8,"全部到期",5000);
    const items=await app.invoke("list_missed_digest");
    assert(items.every(m=>m.reason_kind==="quiet_hours_deferred"));
    assert.deepEqual(items.map(m=>m.title).sort(),entries.map(t=>t.title));
    assert((await app.invoke("list_countdowns")).every(t=>t.status==="finished"));
  } finally {await app.close();}
});

// 只在回环地址提供固定 JSON，分别观测调度提交和探针结果保存这两次写入。
for (const manual of [false,true]) {
  test(manual ? "探针命中后结果写入失败不触发动作" : "调度写入失败时普通提醒和探针调用均为零",async ()=>{
    let requests=0;
    const server=createServer((req,res)=>{
      requests++;
      res.writeHead(200,{"Content-Type":"application/json","Connection":"close"});
      res.end('{"price":88}');
    });
    await new Promise((resolve,reject)=>server.once("error",reject).listen(0,"127.0.0.1",resolve));
    const due=new Date(Date.now()+(manual?3600000:0)).toISOString();
    const watch={
      ...task("条件探针",0), schedule:{type:"watch",check_interval_hours:1},
      state:{next_run_at:due}, condition:{probe_type:"url_fetch",target:"http://127.0.0.1:"+server.address().port,rule:"$.price <= 99"}
    };
    const tasks=manual?[watch]:[watch,{...task("到期提醒",0),state:{next_run_at:due}}];
    let app;
    try {
      app=await launch({tasks,setup:dir=>fs.chmodSync(path.join(dir,"tasks.json"),0o444)});
      const file=path.join(app.dir,"tasks.json");
      if(manual) {
        await assert.rejects(app.invoke("run_watch_now",{id:watch.id}),/失败/);
      } else {
        const checks=await app.invoke("run_reminder_checks");
        assert.equal(checks[0].status,"正常");
        assert.equal(checks[1].status,"异常");
      }
      assert.equal(requests,manual?1:0);
      assert.notEqual(await app.run('document.querySelector("#capsule").dataset.state'),"alert");
      assert.deepEqual(JSON.parse(fs.readFileSync(file,"utf8")),tasks);
      assert(!fs.existsSync(path.join(app.dir,"cache","missed_digest.json")));
      fs.chmodSync(file,0o600);
      if(manual) {
        assert.equal((await app.invoke("run_watch_now",{id:watch.id})).matched,true);
      } else {
        await app.invoke("start_countdown",{durationSecs:600});
      }
      await until(()=>app.run('document.querySelector("#capsule").dataset.state==="alert"'),"恢复写入后执行");
      await until(()=>requests===(manual?2:1),"恢复写入后探针可用",5000);
      if(!manual) await until(()=>app.run('document.querySelector("#alert-queue-badge").textContent==="1/2"'),"两条提醒正常执行");
    } finally {
      server.close();
      if(app) {
        fs.chmodSync(path.join(app.dir,"tasks.json"),0o600);
        await app.close();
      }
    }
  });
}
