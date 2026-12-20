// 真机 Win32 全屏视频窗口自动隐藏 + 普通最大化防误伤 E2E 验证脚本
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
  }
  connect() {
    return new Promise((resolve, reject) => {
      this.ws = new WebSocket(this.wsUrl);
      this.ws.onopen = () => resolve();
      this.ws.onerror = reject;
      this.ws.onmessage = (ev) => {
        const msg = JSON.parse(String(ev.data));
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

  // 预先跳过首次欢迎引导
  fs.writeFileSync(
    path.join(dataDir, "config.json"),
    JSON.stringify({
      ui: {
        onboarding_completed: true,
        hide_in_game: true,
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
      $form.Activate()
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
    console.log("[PASS] 真机 Win32 全屏视频自动隐藏、WebView2 真实恢复与普通最大化 0 误伤 E2E 全部通过！");
  } finally {
    cdp?.close();
    try {
      fs.writeFileSync(signalFile, "close", "utf8");
    } catch {}
    try {
      if (winProc?.pid) spawn("taskkill", ["/PID", String(winProc.pid), "/T", "/F"], { stdio: "ignore" });
    } catch {}
    try {
      proc.kill("SIGTERM");
    } catch {}
    await sleep(300);
    try {
      spawn("taskkill", ["/PID", String(proc.pid), "/T", "/F"], { stdio: "ignore" });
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
