import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import {spawn, spawnSync} from "node:child_process";
import {setTimeout as sleep} from "node:timers/promises";
import assert from "node:assert/strict";

export async function until(fn, label, ms=15000) {
  const end = Date.now()+ms;
  while (Date.now()<end) {
    const value = await fn();
    if (value) return value;
    await sleep(100);
  }
  throw Error("等待超时 " + label);
}

export async function launch({root, ui={}, notify={}, tasks, setup}={}) {
  const dir = root || fs.mkdtempSync(path.join(os.tmpdir(), "capsule140-"));
  const server = net.createServer();
  await new Promise((resolve,reject) => server.once("error",reject).listen(0,"127.0.0.1",resolve));
  const port = server.address().port;
  await new Promise(resolve => server.close(resolve));
  if (!root) {
    fs.writeFileSync(path.join(dir,"config.json"),JSON.stringify({
      ui:{onboarding_completed:true,hide_in_game:false,...ui},
      sensors:{screen_enabled:false,clipboard_enabled:false},
      ingest:{enabled:false},system:{autostart:false},
      notify:{defer_normal_in_fullscreen:false,...notify}
    }));
    if (tasks) fs.writeFileSync(path.join(dir,"tasks.json"),JSON.stringify(tasks));
    setup?.(dir);
  }
  const proc = spawn(process.env.CAPSULE_E2E_EXE || path.resolve(import.meta.dirname,"../../src-tauri/target/release/capsule-reminder.exe"),[],{
    env:{...process.env,CAPSULE_DATA_DIR:dir,WEBVIEW2_USER_DATA_FOLDER:path.join(dir,"wv2"),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:"--remote-debugging-port="+port},stdio:"ignore",windowsHide:true
  });
  const errors=[], sockets=[];
  const close = async ({preserve=false}={}) => {
    for (const ws of sockets) ws.close();
    if (proc.exitCode===null && proc.pid) {
      spawnSync("taskkill",["/PID",String(proc.pid),"/T","/F"],{windowsHide:true});
      await until(()=>proc.exitCode!==null || proc.signalCode, "退出测试实例");
    }
    if (!preserve && path.dirname(dir)===os.tmpdir() && /^capsule140-[A-Za-z0-9]{6}$/.test(path.basename(dir))) {
      fs.rmSync(dir,{recursive:true,maxRetries:3});
    }
    assert.deepEqual(errors,[]);
  };
  async function attach(match) {
    const target = await until(async ()=>{
      if (proc.exitCode!==null) throw Error("隔离实例提前退出 "+proc.exitCode);
      let r;
      try { r=await fetch("http://127.0.0.1:"+port+"/json/list"); }
      catch {return false;}
      return (await r.json()).find(t=>t.type==="page" && match(t.url));
    },"WebView2");
    const ws=new WebSocket(target.webSocketDebuggerUrl);
    sockets.push(ws);
    let id=0;
    const pending=new Map();
    await new Promise((resolve,reject)=>{ws.onopen=resolve;ws.onerror=reject;});
    ws.onmessage=({data})=>{
      const m=JSON.parse(data);
      if(m.method==="Runtime.exceptionThrown" || (m.method==="Runtime.consoleAPICalled" && m.params.type==="error")) errors.push(m.params);
      if(m.id) pending.get(m.id)?.(m);
    };
    function send(method,params={}) {
      const key=++id;
      return new Promise((resolve,reject)=>{
        const timer=setTimeout(()=>reject(Error("CDP 超时 "+method)),15000);
        pending.set(key,m=>{
          clearTimeout(timer);pending.delete(key);
          if(m.error || m.result.exceptionDetails) reject(Error(JSON.stringify(m.error || m.result.exceptionDetails)));
          else resolve(m.result.result?.value);
        });
        ws.send(JSON.stringify({id:key,method,params}));
      });
    }
    await send("Runtime.enable");
    const run=expression=>send("Runtime.evaluate",{expression,awaitPromise:true,returnByValue:true});
    const invoke=(cmd,args={})=>run("window.__TAURI__.core.invoke("+JSON.stringify(cmd)+","+JSON.stringify(args)+")");
    return {run,invoke,send};
  }
  try {
    const main=await attach(url=>url==="http://tauri.localhost/");
    await until(()=>main.run("!!window.__capsulePetRigStats"),"主界面加载");
    return {...main,attach,dir,close,pid:proc.pid};
  } catch(e) {await close(); throw e;}
}

// 仅创建并关闭本次测试的无边框窗口，不改变系统分辨率。
export async function withFullscreen(action) {
  const ps = spawn("powershell.exe",["-NoProfile","-STA","-Command",`
    Add-Type -AssemblyName System.Windows.Forms
    $w=New-Object System.Windows.Forms.Form
    $w.Text="哔哩哔哩 - 视频播放测试"
    $w.FormBorderStyle="None"
    $w.StartPosition="Manual"
    $w.Bounds=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $w.TopMost=$true
    ${focusScript}
    $w.Add_Shown({
      Set-TestForeground $w
      [Console]::WriteLine([CapsuleQA.Focus]::GetForegroundWindow() -eq $w.Handle)
    })
    [void]$w.ShowDialog()
  `],{windowsHide:false});
  try {
    await new Promise((resolve,reject)=>{
      const t=setTimeout(()=>reject(Error("全屏模拟窗口未启动")),10000);
      ps.stdout.once("data",line=>{clearTimeout(t);if(String(line).trim()==="True")resolve();else reject(Error("模拟窗口未获得前台"));});
    });
    return await action();
  } finally {
    if (ps.exitCode===null) ps.kill();
    await until(()=>ps.exitCode!==null || ps.signalCode, "关闭模拟窗口");
  }
}

// 仅用仓库图标构造可重复的十五层绘制负载，避免读取个人皮肤。
export function petFixture(dir) {
  const skin=path.join(dir,"skins","test-pet");
  fs.mkdirSync(skin,{recursive:true});
  fs.writeFileSync(path.join(skin,"theme.css"),":root {}");
  const layers=Array.from({length:15},(_,i)=>{
    const file=i+".png";
    fs.copyFileSync(path.resolve(import.meta.dirname,"../../src-tauri/icons/128x128.png"),path.join(skin,file));
    return {file,x:i*2,y:i*2,w:128,h:128,z:i,name:"图层"+i};
  });
  fs.writeFileSync(path.join(skin,"layers.json"),JSON.stringify({canvas:{w:160,h:160},layers}));
  fs.writeFileSync(path.join(skin,"manifest.json"),JSON.stringify({
    id:"test-pet",name:"基准桌宠",layout:{idle_mode:"pet",idle_width:160,idle_height:160,pet_trigger:"click"},
    assets:{pet_rig:"layers.json",pet_idle:"0.png"}
  }));
}

export async function startPet() {
  const app=await launch({ui:{active_skin:"test-pet",hide_in_game:true,hide_force_exes:["powershell.exe"]},setup:petFixture});
  try {
    await until(()=>app.run("window.__capsulePetRigStats()?.loadedLayers===15"),"载入全部图层",6000);
    return app;
  } catch(e) {await app.close();throw e;}
}

export const focusScript=`
    Add-Type -Namespace CapsuleQA -Name Focus -MemberDefinition '
      [System.Runtime.InteropServices.DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();
      [System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool SetForegroundWindow(System.IntPtr w);
      [System.Runtime.InteropServices.DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(System.IntPtr w,System.IntPtr p);
      [System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a,uint b,bool attach);'
    function Set-TestForeground($w) {
      $a=[CapsuleQA.Focus]::GetWindowThreadProcessId($w.Handle,[IntPtr]::Zero)
      $b=[CapsuleQA.Focus]::GetWindowThreadProcessId([CapsuleQA.Focus]::GetForegroundWindow(),[IntPtr]::Zero)
      $attached=$a -ne $b -and [CapsuleQA.Focus]::AttachThreadInput($a,$b,$true)
      try {$w.Activate();[void][CapsuleQA.Focus]::SetForegroundWindow($w.Handle)}
      finally {if ($attached) {[void][CapsuleQA.Focus]::AttachThreadInput($a,$b,$false)}}
    }
`;
