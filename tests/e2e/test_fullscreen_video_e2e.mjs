// 真机 Win32 全屏视频窗口自动隐藏 + 普通最大化防误伤 E2E 验证脚本
import {focusScript} from "./isolated.mjs";
import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const EXE_PATH = process.env.CAPSULE_E2E_EXE || path.resolve(__dirname, "../../src-tauri/target/release/capsule-reminder.exe");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function getFreePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.listen(0, "127.0.0.1", () => {
      const port = srv.address().port;
      srv.close(() => resolve(port));
    });
    srv.on("error", reject);
  });
}

function fetchJson(url) {
  return new Promise((resolve, reject) => {
    http
      .get(url, (res) => {
        let data = "";
        res.on("data", (c) => (data += c));
        res.on("end", () => {
          try {
            resolve(JSON.parse(data));
          } catch (e) {
            reject(e);
          }
        });
      })
      .on("error", reject);
  });
}

async function waitCdpTarget(port, pred, timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const list = await fetchJson(`http://127.0.0.1:${port}/json/list`);
      const hit = list.find(pred);
      if (hit) return hit;
    } catch {}
    await sleep(250);
  }
  return null;
}

class SimpleCdp {
  constructor(wsUrl) {
    this.wsUrl = wsUrl;
    this.id = 0;
    this.pending = new Map();
    this.errors = [];
  }
  connect() {
    return new Promise((resolve, reject) => {
      this.ws = new WebSocket(this.wsUrl);
      this.ws.onopen = () => resolve();
      this.ws.onerror = reject;
      this.ws.onmessage = (ev) => {
        const msg = JSON.parse(String(ev.data));
        if (msg.method === "Runtime.exceptionThrown" ||
          (msg.method === "Runtime.consoleAPICalled" && msg.params.type === "error")) {
          this.errors.push(msg.params);
        }
        if (msg.id && this.pending.has(msg.id)) {
          const { resolve: res, reject: rej } = this.pending.get(msg.id);
          this.pending.delete(msg.id);
          if (msg.error) rej(new Error(msg.error.message));
          else res(msg.result);
        }
      };
    });
  }
  send(method, params = {}) {
    const id = ++this.id;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  async eval(expr) {
    const r = await this.send("Runtime.evaluate", {
      expression: expr,
      awaitPromise: true,
      returnByValue: true,
    });
    if (r?.exceptionDetails) {
      throw new Error(JSON.stringify(r.exceptionDetails));
    }
    return r?.result?.value;
  }
  close() {
    try {
      this.ws?.close();
    } catch {}
  }
}

async function main() {
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), "capsule_fs_video_e2e_"));
  const wv2Dir = path.join(dataDir, "wv2");
  const cdpPort = await getFreePort();
  const signalFile = path.join(dataDir, "win_mode.txt");
  fs.writeFileSync(signalFile, "maximized", "utf8");

  // 在隔离测试目录内置一个最小桌宠皮肤，以便真机测试覆盖 pet_passthrough（悬停移开穿透切换）链路
  const testPetDir = path.join(dataDir, "skins", "test-pet");
  fs.mkdirSync(testPetDir, { recursive: true });
  const tinyPng = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
    "base64",
  );
  fs.writeFileSync(path.join(testPetDir, "pet_idle.png"), tinyPng);
  fs.writeFileSync(path.join(testPetDir, "theme.css"), ":root {}", "utf8");
  fs.writeFileSync(
    path.join(testPetDir, "manifest.json"),
    JSON.stringify({
      id: "test-pet",
      name: "Test Pet",
      layout: {
        idle_mode: "pet",
        idle_width: 120,
        idle_height: 120,
        pet_trigger: "click",
      },
      assets: {
        pet_idle: "pet_idle.png",
      },
    }),
    "utf8",
  );

  // 预先跳过首次欢迎引导并启用测试桌宠皮肤
  fs.writeFileSync(
    path.join(dataDir, "config.json"),
    JSON.stringify({
      system: {autostart:false},
      sensors: {screen_enabled:false, clipboard_enabled:false},
      ingest: {enabled:false},
      ui: {
        onboarding_completed: true,
        hide_in_game: true,
        active_skin: "test-pet",
      },
    }),
    "utf8",
  );

  const proc = spawn(EXE_PATH, [], {
    env: {
      ...process.env,
      CAPSULE_DATA_DIR: dataDir,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${cdpPort}`,
      WEBVIEW2_USER_DATA_FOLDER: wv2Dir,
    },
    stdio: "ignore",
  });

  // 拉起一个真实 WinForms 窗口（powershell.exe 位于 NON_GAME_EXES 中，完美模拟 Chrome/PotPlayer 行为）
  const psScript = `
${focusScript}
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$form = New-Object System.Windows.Forms.Form
$form.Text = "哔哩哔哩 - 视频播放测试"
$form.BackColor = [System.Drawing.Color]::Black
$form.StartPosition = "Manual"
$form.FormBorderStyle = "Sizable"
$form.WindowState = "Maximized"
$sig = ${JSON.stringify(signalFile)}
$curMode = "maximized"
$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 150
$timer.Add_Tick({
  if (-not (Test-Path $sig)) { $form.Close(); return }
  $m = (Get-Content -Raw $sig).Trim()
  if ($m -eq "close") { $form.Close(); return }
  if ($m -ne $curMode) {
    $curMode = $m
    if ($m -eq "fullscreen") {
      $form.WindowState = "Normal"
      $form.FormBorderStyle = "None"
      $form.Bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
      $form.TopMost = $true
      Set-TestForeground $form
    }
  }
})
$timer.Start()
[void]$form.ShowDialog()
`;

  let cdp = null;
  let winProc = null;
  try {
    const target = await waitCdpTarget(
      cdpPort,
      (t) => t.type === "page" && t.url === "http://tauri.localhost/",
    );
    assert(target, "未找到主窗口 CDP Target");
    cdp = new SimpleCdp(target.webSocketDebuggerUrl);
    await cdp.connect();
    await cdp.send("Runtime.enable");
    await sleep(2000); // 等待 1.5s 哨兵冷启动窗口结束

    // 1) 打开普通最大化窗口（NON_GAME_EXES），确认不会误隐藏
    winProc = spawn("powershell.exe", ["-NoProfile", "-STA", "-Command", psScript], {
      stdio: "ignore",
    });
    await sleep(2200);
    const maxStatus = await cdp.eval(`window.__TAURI__.core.invoke("get_game_hide_status")`);
    console.log("[STEP 1] 普通最大化窗口状态:", JSON.stringify(maxStatus));
    assert.equal(maxStatus?.hidden, false, `普通最大化窗口不应误触发隐藏: ${JSON.stringify(maxStatus)}`);

    // 2) 切换为无边框真全屏视频窗口，确认 3 秒内立即隐藏
    fs.writeFileSync(signalFile, "fullscreen", "utf8");
    let fsStatus = null;
    for (let i = 0; i < 20; i++) {
      await sleep(250);
      fsStatus = await cdp.eval(`window.__TAURI__.core.invoke("get_game_hide_status")`);
      if (fsStatus?.hidden === true) break;
    }
    console.log("[STEP 2] 真全屏视频窗口状态:", JSON.stringify(fsStatus));
    assert.equal(fsStatus?.hidden, true, `真全屏视频窗口应自动隐藏: ${JSON.stringify(fsStatus)}`);
    assert(
      typeof fsStatus?.game_name === "string" && fsStatus.game_name.includes("视频播放测试"),
      `应识别全屏窗口标题: ${JSON.stringify(fsStatus)}`,
    );

    // 3) 关闭全屏视频窗口，确认防抖后快速自动恢复显示（前台事件即时唤醒 + 隐藏期 350ms 高频复查）
    const restoreStartedAt = Date.now();
    fs.writeFileSync(signalFile, "close", "utf8");
    let restoredStatus = null;
    for (let i = 0; i < 60; i++) {
      await sleep(100);
      restoredStatus = await cdp.eval(`window.__TAURI__.core.invoke("get_game_hide_status")`);
      if (restoredStatus?.hidden === false) break;
    }
    const restoreMs = Date.now() - restoreStartedAt;
    console.log("[STEP 3] 退出全屏后恢复状态:", JSON.stringify(restoredStatus), `耗时 ${restoreMs}ms`);
    assert.equal(
      restoredStatus?.hidden,
      false,
      `退出全屏后应自动恢复显示: ${JSON.stringify(restoredStatus)}`,
    );
    // 关闭窗口由 150ms 定时器轮询信号文件触发，扣除该延迟后仍应在 1.6s 内恢复
    assert(restoreMs <= 1600, `退出全屏后恢复过慢: ${restoreMs}ms`);

    // 关键真机渲染校验：确认 WebView2 控制器已真正恢复 IsVisible(true)（document.visibilityState === "visible" 且 rAF 恢复绘制），杜绝“窗口句柄可见但页面全透明空白”假恢复
    await sleep(220);
    const webviewRender = await cdp.eval(`(async () => {
      const winVis = await window.__TAURI__.window.getCurrentWindow().isVisible();
      const docVis = document.visibilityState;
      const rafFired = await new Promise((resolve) => {
        let done = false;
        const timer = setTimeout(() => { if (!done) { done = true; resolve(false); } }, 650);
        requestAnimationFrame(() => {
          if (!done) { done = true; clearTimeout(timer); resolve(true); }
        });
      });
      return { winVis, docVis, rafFired };
    })()`);
    console.log("[STEP 4] WebView2 渲染恢复实测:", JSON.stringify(webviewRender));
    assert.equal(webviewRender?.winVis, true, `恢复后窗口应可见: ${JSON.stringify(webviewRender)}`);
    assert.equal(webviewRender?.docVis, "visible", `恢复后 WebView2 页面 visibilityState 应为 visible（防止 SetIsVisible(false) 残留导致透明空白）: ${JSON.stringify(webviewRender)}`);
    assert.equal(webviewRender?.rafFired, true, `恢复后 rAF 应立即恢复绘制: ${JSON.stringify(webviewRender)}`);

    // 4b) 关键回归：恢复后模拟用户把光标放到桌宠上再移开（连续切换 set_pet_passthrough false -> true -> false -> true），
    //     确认窗口绝不会因 tao WindowFlags::VISIBLE 失步而突然自动隐藏！
    const hoverLeaveCheck = await cdp.eval(`(async () => {
      const wait = (ms) => new Promise((r) => setTimeout(r, ms));
      const p1 = await window.__TAURI__.core.invoke("set_pet_passthrough", { enabled: false });
      await wait(80);
      const p2 = await window.__TAURI__.core.invoke("set_pet_passthrough", { enabled: true });
      await wait(120);
      const p3 = await window.__TAURI__.core.invoke("set_pet_passthrough", { enabled: false });
      await wait(80);
      const p4 = await window.__TAURI__.core.invoke("set_pet_passthrough", { enabled: true });
      await wait(220);
      const winVis = await window.__TAURI__.window.getCurrentWindow().isVisible();
      const docVis = document.visibilityState;
      return { p1, p2, p3, p4, winVis, docVis };
    })()`);
    console.log("[STEP 4b] 恢复后悬停再移开（穿透切换）回归实测:", JSON.stringify(hoverLeaveCheck));
    assert.equal(hoverLeaveCheck?.p2, true, `桌宠待机态应启用穿透: ${JSON.stringify(hoverLeaveCheck)}`);
    assert.equal(hoverLeaveCheck?.winVis, true, `光标放上去再拿开绝不可自动隐藏窗口: ${JSON.stringify(hoverLeaveCheck)}`);
    assert.equal(hoverLeaveCheck?.docVis, "visible", `悬停移开后页面应保持 visible: ${JSON.stringify(hoverLeaveCheck)}`);

    // 5) 连续第 2 轮：模拟 PC 游戏窗口（窗口化即可触发隐藏）+ 独占全屏分辨率切换导致的隐藏窗口错位 -> 退出游戏自动恢复并重新贴边
    await cdp.eval(`(async () => {
      const cfg = await window.__TAURI__.core.invoke("get_config");
      cfg.ui.hide_force_exes = ["powershell.exe"];
      await window.__TAURI__.core.invoke("save_config", { config: cfg });
      return true;
    })()`);
    const gameSigFile = path.join(dataDir, "game_mode.txt");
    fs.writeFileSync(gameSigFile, "open", "utf8");
    const gamePsScript = `
${focusScript}
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$form = New-Object System.Windows.Forms.Form
$form.Text = "模拟游戏窗口 - 回归测试"
$form.BackColor = [System.Drawing.Color]::DarkSlateGray
$form.StartPosition = "Manual"
$form.Bounds = New-Object System.Drawing.Rectangle(180, 140, 860, 560)
$form.TopMost = $true
$sig = ${JSON.stringify(gameSigFile)}
$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 120
$timer.Add_Tick({
  if (-not (Test-Path $sig)) { $form.Close(); return }
  $m = (Get-Content -Raw $sig).Trim()
  if ($m -eq "close") { $form.Close(); return }
})
$timer.Start()
$form.Add_Shown({ Set-TestForeground $form })
[void]$form.ShowDialog()
`;
    const gameProc = spawn("powershell.exe", ["-NoProfile", "-STA", "-Command", gamePsScript], {
      stdio: "ignore",
    });
    try {
      let gameHideStatus = null;
      for (let i = 0; i < 20; i++) {
        await sleep(200);
        gameHideStatus = await cdp.eval(`window.__TAURI__.core.invoke("get_game_hide_status")`);
        if (gameHideStatus?.hidden === true) break;
      }
      console.log("[STEP 5a] 模拟游戏窗口隐藏状态:", JSON.stringify(gameHideStatus));
      assert.equal(gameHideStatus?.hidden, true, `游戏窗口应立即触发自动隐藏: ${JSON.stringify(gameHideStatus)}`);

      // 在窗口隐藏期间模拟独占全屏游戏 4:3 分辨率切换：把隐藏态主 HWND 强行挤到屏幕中左部 (x=280, y=260)
      const displaceScript = `
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class DisplaceTest {
    public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lp);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, System.Text.StringBuilder sb, int max);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
}
"@
$targetPid = ${proc.pid}
$moved = $false
$cb = [DisplaceTest+EnumProc]{
    param($h, $l)
    $p = [uint32]0; [void][DisplaceTest]::GetWindowThreadProcessId($h, [ref]$p)
    if ($p -eq $targetPid) {
        $sb = New-Object System.Text.StringBuilder 64
        [void][DisplaceTest]::GetWindowText($h, $sb, 64)
        if ($sb.ToString() -eq "Capsule Reminder") {
            [void][DisplaceTest]::SetWindowPos($h, [IntPtr]::Zero, 280, 260, 0, 0, 0x0001 -bor 0x0004 -bor 0x0010)
            $script:moved = $true
            return $false
        }
    }
    return $true
}
[void][DisplaceTest]::EnumWindows($cb, [IntPtr]::Zero)
Write-Output $moved
`;
      await new Promise((resolve) => {
        const dp = spawn("powershell.exe", ["-NoProfile", "-Command", displaceScript], { stdio: "ignore" });
        dp.on("exit", () => resolve());
      });

      const gameRestoreStart = Date.now();
      fs.writeFileSync(gameSigFile, "close", "utf8");
      let gameRestored = null;
      for (let i = 0; i < 60; i++) {
        await sleep(100);
        gameRestored = await cdp.eval(`window.__TAURI__.core.invoke("get_game_hide_status")`);
        if (gameRestored?.hidden === false) break;
      }
      const gameRestoreMs = Date.now() - gameRestoreStart;
      console.log("[STEP 5b] 退出游戏后恢复状态:", JSON.stringify(gameRestored), `耗时 ${gameRestoreMs}ms`);
      assert.equal(gameRestored?.hidden, false, `退出游戏后应自动恢复: ${JSON.stringify(gameRestored)}`);
      assert(gameRestoreMs <= 1600, `退出游戏后恢复过慢: ${gameRestoreMs}ms`);

      // 等待 +450ms 自愈重贴边完成，检验连续第 2 轮恢复后 WebView2 仍真正可见、rAF 正常且窗口已自动回弹至屏幕右边缘
      await sleep(600);
      const cycle2Check = await cdp.eval(`(async () => {
        const wait = (ms) => new Promise((r) => setTimeout(r, ms));
        const win = window.__TAURI__.window.getCurrentWindow();
        await window.__TAURI__.core.invoke("set_pet_passthrough", { enabled: false });
        await wait(80);
        await window.__TAURI__.core.invoke("set_pet_passthrough", { enabled: true });
        await wait(160);
        const winVis = await win.isVisible();
        const pos = await win.outerPosition();
        const size = await win.outerSize();
        const mon = await window.__TAURI__.window.currentMonitor();
        const docVis = document.visibilityState;
        const rafFired = await new Promise((resolve) => {
          let done = false;
          const timer = setTimeout(() => { if (!done) { done = true; resolve(false); } }, 650);
          requestAnimationFrame(() => {
            if (!done) { done = true; clearTimeout(timer); resolve(true); }
          });
        });
        const monRight = mon ? mon.position.x + mon.size.width : 0;
        const winRight = pos.x + size.width;
        return { winVis, docVis, rafFired, posX: pos.x, winRight, monRight };
      })()`);
      console.log("[STEP 5c] 第 2 轮退出游戏恢复 + 分辨率位移重贴边实测:", JSON.stringify(cycle2Check));
      assert.equal(cycle2Check?.winVis, true, `第 2 轮恢复后窗口应可见: ${JSON.stringify(cycle2Check)}`);
      assert.equal(cycle2Check?.docVis, "visible", `第 2 轮恢复后 WebView2 应 visible: ${JSON.stringify(cycle2Check)}`);
      assert.equal(cycle2Check?.rafFired, true, `第 2 轮恢复后 rAF 应正常绘制: ${JSON.stringify(cycle2Check)}`);
      assert(
        cycle2Check.monRight > 0 && Math.abs(cycle2Check.monRight - cycle2Check.winRight) <= 40,
        `分辨率位移后应自动回弹贴边而非滞留在屏幕中间: ${JSON.stringify(cycle2Check)}`,
      );
    } finally {
      try {
        fs.writeFileSync(gameSigFile, "close", "utf8");
      } catch {}
      try {
        if (gameProc?.pid && gameProc.exitCode === null) spawn("taskkill", ["/PID", String(gameProc.pid), "/T", "/F"], { stdio: "ignore" });
      } catch {}
    }

    assert.deepEqual(cdp.errors, []);
    console.log("[PASS] 真机 Win32 全屏视频 + 多轮游戏隐藏恢复 + 分辨率错位重贴边 E2E 全部通过！");
  } finally {
    cdp?.close();
    try {
      fs.writeFileSync(signalFile, "close", "utf8");
    } catch {}
    try {
      if (winProc?.pid && winProc.exitCode === null) spawn("taskkill", ["/PID", String(winProc.pid), "/T", "/F"], { stdio: "ignore" });
    } catch {}
    try {
      proc.kill("SIGTERM");
    } catch {}
    await sleep(300);
    try {
      if (proc.exitCode === null) spawn("taskkill", ["/PID", String(proc.pid), "/T", "/F"], { stdio: "ignore" });
    } catch {}
    await sleep(350);
    try {
      fs.rmSync(dataDir, { recursive: true, force: true });
    } catch {}
  }
}

main().catch((err) => {
  console.error("FULLSCREEN VIDEO E2E FAILED:", err);
  process.exit(1);
});
