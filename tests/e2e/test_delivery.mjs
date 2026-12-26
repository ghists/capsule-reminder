import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import {launch,until,withFullscreen} from "./isolated.mjs";

test("启动已到期的提醒只显示一次",async ()=>{
  const app=await launch({tasks:[{id:"boot",title:"启动测试",schedule:{type:"once",run_at:new Date().toISOString()},actions:[{type:"notify",message:"启动测试",sound:false}]}]});
  try {
    assert.equal((await app.invoke("list_tasks"))[0].enabled,false);
    await until(()=>app.run('document.querySelector("#alert-title").textContent==="启动测试"'),"收到启动提醒",3500);
    await app.invoke("mark_ui_ready");
    await app.run('document.querySelector("#btn-alert-dismiss").click()');
    await until(()=>app.run('document.querySelector("#capsule").dataset.state==="idle"'),"队列清空");
  } finally {await app.close();}
});

test("免打扰时倒计时进入补报箱",async ()=>{
  const time=d=>new Date(Date.now()+d).toTimeString().slice(0,5);
  const app=await launch({notify:{quiet_hours_enabled:true,quiet_hours_start:time(-3600000),quiet_hours_end:time(3600000)}});
  try {
    await app.invoke("start_countdown",{title:"静音测试",durationSecs:1});
    await until(async ()=>(await app.invoke("list_missed_digest")).some(m=>m.reason_kind==="quiet_hours_deferred"),"免打扰补报",4500);
    assert.equal((await app.invoke("list_missed_digest"))[0].title,"静音测试");
    assert.notEqual(await app.run('document.querySelector("#capsule").dataset.state'),"alert");
  } finally {await app.close();}
});

for (const hide of [true,false]) {
  const reason=hide?"game_deferred":"fullscreen_deferred";
  test("倒计时按防打扰策略进入补报箱 "+reason, async ()=>{
    const app=await launch({ui:{hide_in_game:hide,hide_force_exes:["powershell.exe"]},
      notify:{defer_normal_in_fullscreen:!hide}});
    try {
      await new Promise(resolve=>setTimeout(resolve,1700));
      await withFullscreen(async ()=>{
        if (hide) await until(async ()=>(await app.invoke("get_game_hide_status")).hidden,"游戏隐藏");
        await app.invoke("start_countdown",{title:reason,durationSecs:1});
        await until(async ()=>(await app.invoke("list_missed_digest")).some(m=>m.reason_kind===reason),reason,4500);
        assert.notEqual(await app.run('document.querySelector("#capsule").dataset.state'),"alert");
      });
    } finally {await app.close();}
  });
}

test("再计时沿用原题且不覆盖已进入休息的番茄钟",async ()=>{
  const app=await launch();
  try {
    const old=await app.invoke("start_task_pomodoro",{title:"独立专注",focusSecs:1,breakSecs:60});
    await until(()=>app.run('document.querySelector("#capsule").dataset.state==="alert"'),"番茄钟到期");
    await app.run('document.querySelector("#btn-alert-snooze").click()');
    await until(()=>app.run('document.querySelector("#capsule").dataset.state==="idle"'),"再计时完成");
    const data=JSON.parse(fs.readFileSync(path.join(app.dir,"cache","countdown.json"),"utf8"));
    assert.equal(data.length,2);
    assert(data.some(t=>t.id===old.id && t.pomodoro_enabled && t.total_secs===60 && t.status==="running"));
    assert(data.some(t=>t.id!==old.id && t.title==="独立专注" && t.total_secs===300));
  } finally {await app.close();}
});
