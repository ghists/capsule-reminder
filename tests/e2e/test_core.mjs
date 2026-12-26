import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import {launch,until} from "./isolated.mjs";

test("本地解析、周期修改、跳过、暂停、延后及删除后缓存一致",async ()=>{
  const app=await launch();
  try {
    const preview=await app.invoke("parse_natural_language",{input:"每天早上八点喝水"});
    assert.equal(preview.source,"local");
    assert.equal(preview.task.schedule.type,"cron");
    const task=await app.invoke("save_task",{task:preview.task});
    const id=task.id;
    const after=await app.invoke("skip_task_occurrence",{id});
    assert(Date.parse(after.state.next_run_at)>Date.parse(task.state.next_run_at));
    await app.invoke("toggle_task",{id,enabled:false});
    assert.equal((await app.invoke("list_tasks"))[0].enabled,false);
    await app.invoke("toggle_task",{id,enabled:true});
    await app.invoke("snooze_task_preset",{id,preset:"15m"});
    const persisted=JSON.parse(fs.readFileSync(path.join(app.dir,"tasks.json"),"utf8"));
    assert(Date.parse(persisted[0].state.snooze_until)>Date.now()+840000);
    await app.invoke("delete_task",{id});
    assert.deepEqual(await app.invoke("list_tasks"),[]);
  } finally {await app.close();}
});

test("同刻提醒入队，连点只延后一项，下一条可确认",async ()=>{
  const app=await launch();
  try {
    const run_at=new Date(Date.now()+3500).toISOString();
    for(const title of ["队列一","队列二"]) {
      await app.invoke("save_task",{task:{id:"",title,schedule:{type:"once",run_at},
        actions:[{type:"notify",message:title,sound:false}]}});
    }
    await until(()=>app.run('document.querySelector("#alert-queue-badge").textContent==="1/2"'),"两项都到达",8500);
    const first=await app.run('document.querySelector("#alert-title").textContent');
    await app.run('document.querySelector("#btn-alert-snooze").click();document.querySelector("#btn-alert-snooze").click()');
    await until(()=>app.run('document.querySelector("#alert-queue-badge").hidden'),"已处理第一项");
    assert.equal(await app.run('document.querySelector("#capsule").dataset.state'),"alert");
    assert.notEqual(await app.run('document.querySelector("#alert-title").textContent'),first);
    assert.deepEqual((await app.invoke("list_tasks")).filter(t=>t.state.snooze_until).map(t=>t.title),[first]);
    await app.run('document.querySelector("#btn-alert-dismiss").click()');
    await until(()=>app.run('document.querySelector("#capsule").dataset.state==="idle"'),"确认后收起");
  } finally {await app.close();}
});

test("桌宠存档、日历导出和全量备份恢复",async ()=>{
  const app=await launch();
  try {
    const progress={score:12};
    await app.invoke("save_pet_game_progress",{progress});
    assert.deepEqual(await app.invoke("get_pet_game_progress"),progress);
    const preview=await app.invoke("parse_natural_language",{input:"20分钟后喝水"});
    const task=await app.invoke("save_task",{task:preview.task});
    const ics=path.join(app.dir,"export.ics");
    await app.invoke("export_calendar_ics",{path:ics});
    assert.match(fs.readFileSync(ics,"utf8"),/BEGIN:VEVENT/);
    const backup=path.join(app.dir,"export.json");
    await app.invoke("export_full_backup",{path:backup,includeSecrets:false});
    await app.invoke("delete_task",{id:task.id});
    await app.invoke("import_full_backup",{path:backup,mergeTasks:false,keepCurrentSecrets:true});
    assert.equal((await app.invoke("list_tasks"))[0].id,task.id);
  } finally {await app.close();}
});
