// 只统计本次启动的主进程及其 WebView2 子树。工作集含共享页，私有字节独立统计。
import {launch,startPet,until,withFullscreen} from "./isolated.mjs";
import {execFileSync} from "node:child_process";
import assert from "node:assert/strict";
import {setTimeout as sleep} from "node:timers/promises";
import fs from "node:fs";
import path from "node:path";
import os from "node:os";

const results=[];
function sample(app,label) {
  const raw=execFileSync("powershell.exe",["-NoProfile","-Command",`
    $ErrorActionPreference="Stop"
    $ids=@(${app.pid})
    $wv=Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" -Property ProcessId,ParentProcessId
    do {
      $add=@($wv | Where-Object {$ids -contains $_.ParentProcessId -and $ids -notcontains $_.ProcessId} | ForEach-Object {$_.ProcessId})
      $ids+=$add
    } while($add.Count)
    Get-Process -Id $ids | Select-Object Id,Name,WorkingSet64,PrivateMemorySize64 | ConvertTo-Json -Compress
  `],{windowsHide:true,encoding:"utf8"});
  const tree=JSON.parse(raw);
  assert(Array.isArray(tree) && tree.some(p=>p.Id===app.pid) && tree.some(p=>p.Name==="msedgewebview2"));
  const mib=k=>Number((tree.reduce((n,p)=>n+p[k],0)/1048576).toFixed(2));
  const row={label,time:new Date().toISOString(),processes:tree.length,wsMiB:mib("WorkingSet64"),privateMiB:mib("PrivateMemorySize64")};
  results.push({...row,tree});
  console.log(JSON.stringify(row));
}
const pill=await launch();
try {
  await sleep(4500);
  sample(pill,"纯胶囊待机");
} finally {await pill.close();}

const app=await startPet();
try {
  await sleep(4500);
  assert(await app.run("window.__capsulePetRigStats().isRunning"));
  sample(app,"桌宠静止");
  // 走真实 Tauri 事件和渲染路径，避免向用户的前台应用注入系统按键。
  await app.run(`(()=>{
    let i=0;
    window.pulseTimer=setInterval(()=>{
      i++;
      window.__TAURI__.event.emitTo("main","capsule://pet-input",{
        mouse_nx:0.5+Math.sin(i)*0.3,mouse_ny:0.4,look_x:Math.sin(i),look_y:Math.cos(i),
        left_tap:true,mouse_taps:["LMB"],tapped_slots:[1],tapped_labels:["A"],active_slots:[1],
      });
    },80);
  })()`);
  await sleep(6000);
  assert(await app.run("window.__capsulePetRigStats().lastTapAt>0"));
  sample(app,"持续键鼠事件回放");
  await app.run("clearInterval(window.pulseTimer)");
  await withFullscreen(async ()=>{
    await until(async ()=>(await app.invoke("get_game_hide_status")).hidden,"游戏自动隐藏");
    await sleep(2000);
    assert(!await app.run("window.__TAURI__.window.getCurrentWindow().isVisible()"));
    sample(app,"游戏自动隐藏");
  });
  await until(async ()=>!(await app.invoke("get_game_hide_status")).hidden,"游戏退出恢复");
  await sleep(2500);
  assert(await app.run("window.__TAURI__.window.getCurrentWindow().isVisible()"));
  const start=performance.now();
  for(const seconds of [0,60,120,180,240,300]) {
    await sleep(Math.max(0,start+seconds*1000-performance.now()));
    sample(app,"恢复后静置"+seconds+"秒");
  }
  assert(performance.now()-start>=300000);
} finally {await app.close();}
fs.writeFileSync(path.join(process.env.CAPSULE_E2E_OUT || os.tmpdir(),"memory.json"),JSON.stringify(results,null,2));
