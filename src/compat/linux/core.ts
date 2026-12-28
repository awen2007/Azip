import { invoke as tauriInvoke } from "@tauri-apps/api-v1/tauri";
import { listen } from "@tauri-apps/api-v1/event";

let nextChannelId = 0;

/** Tauri 1 没有 IPC Channel，用同名事件模拟 Tauri 2 的前端接口。 */
export class Channel<T = unknown> {
  readonly id = `azip:progress:${Date.now()}:${nextChannelId++}`;
  onmessage: ((message: T) => void) | undefined;
  readonly ready: Promise<void>;
  private unlisten: (() => void) | undefined;

  constructor() {
    this.ready = listen<T>(this.id, (event) => this.onmessage?.(event.payload)).then((unlisten) => {
      this.unlisten = unlisten;
    });
  }

  toJSON() {
    return this.id;
  }

  async dispose() {
    await this.ready;
    this.unlisten?.();
    this.unlisten = undefined;
  }
}

export async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const channel = args?.onProgress;
  if (channel instanceof Channel) await channel.ready;
  try {
    const payload = channel instanceof Channel ? { ...args, onProgress: channel.id } : args;
    return await tauriInvoke<T>(command, payload);
  } finally {
    if (channel instanceof Channel) await channel.dispose();
  }
}
