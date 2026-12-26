import {startPet,until} from "./isolated.mjs";
import {execFileSync} from "node:child_process";
import assert from "node:assert/strict";
import {setTimeout as sleep} from "node:timers/promises";

const app=await startPet();
try {
  await app.run(`(async()=>{
    window.pulses=0;
    await window.__TAURI__.event.listen("capsule://pet-input",()=>window.pulses++);
  })()`);
  const move=async x=>app.run(`window.__TAURI__.window.getCurrentWindow().setPosition(new window.__TAURI__.dpi.PhysicalPosition(${x},180))`);
  await sleep(900);
  await move(160);
  await until(()=>app.run("window.pulses>0"),"桌宠已响应位置变化");
  const ok=execFileSync("powershell.exe",["-NoProfile","-Command",`(Get-Process -Id ${app.pid}).CloseMainWindow()`],{windowsHide:true});
  assert.equal(String(ok).trim(),"True");
  await until(async ()=>!await app.run("window.__TAURI__.window.getCurrentWindow().isVisible()"),"手动隐藏");
  await sleep(500);
  await app.run("window.pulses=0");
  await move(201);
  await sleep(500);
  assert.equal(await app.run("window.pulses"),0,"手动隐藏后仍发送桌宠输入事件");
  await app.invoke("start_countdown",{title:"后台调度",durationSecs:1});
  await until(()=>app.run('document.querySelector("#capsule").dataset.state==="alert"'),"隐藏后调度正常");
  console.log("通过 手动隐藏暂停输入，后台倒计时正常");
} finally {await app.close();}
