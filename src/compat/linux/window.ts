import { getCurrent } from "@tauri-apps/api-v1/window";

interface Tauri1FileDropPayload {
  type: "hover" | "drop" | "cancel";
  paths?: string[];
}

/**
 * Tauri 2 的 onDragDropEvent 适配：Tauri 1 只有 onFileDropEvent，
 * 事件类型为 hover / drop / cancel，且 cancel 不带 paths。
 */
export function getCurrentWindow() {
  const current = getCurrent();
  return {
    async onDragDropEvent(
      handler: (event: { payload: { type: string; paths: string[] } }) => void,
    ): Promise<() => void> {
      return current.onFileDropEvent((event) => {
        const payload = event.payload as Tauri1FileDropPayload;
        if (payload.type === "hover") {
          handler({ ...event, payload: { type: "enter", paths: payload.paths ?? [] } });
        } else if (payload.type === "drop") {
          handler({ ...event, payload: { type: "drop", paths: payload.paths ?? [] } });
        } else {
          handler({ ...event, payload: { type: "leave", paths: [] } });
        }
      });
    },
  };
}
