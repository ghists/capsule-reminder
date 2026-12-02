// 胶囊剪贴板图片提取与标准化编码（无第三方依赖）

/**
 * 将 Uint8Array 分块安全编码为标准 Base64，避免大数组 apply 调用栈溢出
 * @param {Uint8Array} bytes
 * @returns {string}
 */
export function encodeUint8ToBase64(bytes) {
  const chunkSize = 16384;
  let binary = "";
  for (let i = 0; i < bytes.length; i += chunkSize) {
    const slice = bytes.subarray(i, Math.min(i + chunkSize, bytes.length));
    binary += String.fromCharCode(...slice);
  }
  return btoa(binary);
}

/**
 * 从 Paste 事件的 clipboardData 提取图片文件并缩放为 BGRA/RGBA 离线 OCR 负载
 * @param {DataTransfer|null|undefined} clipboardData
 * @param {number} maxDim
 * @returns {Promise<{width: number, height: number, rgbaBase64: string}|null>}
 */
export async function extractClipboardImagePayload(clipboardData, maxDim = 1600) {
  if (!clipboardData?.items?.length) return null;

  let imageFile = null;
  for (const item of clipboardData.items) {
    if (item.kind === "file" && String(item.type || "").startsWith("image/")) {
      imageFile = item.getAsFile();
      if (imageFile) break;
    }
  }
  if (!imageFile) return null;

  const bitmap = await createImageBitmap(imageFile);
  try {
    const srcW = Math.max(1, bitmap.width);
    const srcH = Math.max(1, bitmap.height);
    const longest = Math.max(srcW, srcH);
    const scale = longest > maxDim ? maxDim / longest : 1;
    const drawW = Math.max(1, Math.round(srcW * scale));
    const drawH = Math.max(1, Math.round(srcH * scale));
    const canvasW = Math.max(16, drawW);
    const canvasH = Math.max(16, drawH);

    const canvas = document.createElement("canvas");
    canvas.width = canvasW;
    canvas.height = canvasH;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    if (!ctx) {
      throw new Error("无法创建离屏画布上下文");
    }

    // 铺设不透明白底，避免透明 PNG 截图叠底发黑影响 WinRT OCR 识别率
    ctx.fillStyle = "#ffffff";
    ctx.fillRect(0, 0, canvasW, canvasH);
    ctx.drawImage(bitmap, 0, 0, drawW, drawH);

    const imgData = ctx.getImageData(0, 0, canvasW, canvasH);
    const rgbaBase64 = encodeUint8ToBase64(new Uint8Array(imgData.data.buffer));
    return {
      width: canvasW,
      height: canvasH,
      rgbaBase64,
    };
  } finally {
    bitmap.close?.();
  }
}
