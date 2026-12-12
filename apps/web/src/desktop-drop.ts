import { MAX_ATTACHMENTS, MAX_FILE_BYTES } from "./chat-attachments.ts";

export async function desktopDrop(selection: number | null): Promise<File[]> {
  const desktop = window.__TAURI_INTERNALS__;
  if (!desktop) throw new Error("Desktop unavailable");
  const data = await desktop.invoke("take_attachment_drop", { selection });
  const view = new DataView(data);
  const decoder = new TextDecoder("utf-8", { fatal: true });
  const files: File[] = [];
  let offset = 0;
  while (offset < view.byteLength) {
    const length = view.getUint8(offset++);
    const name = decoder.decode(new Uint8Array(data, offset, length));
    offset += length;
    const size = view.getUint32(offset, true);
    offset += 4;
    if (files.length >= MAX_ATTACHMENTS || !size || size > MAX_FILE_BYTES || name.includes("\\") || /^[a-z]:/i.test(name) || name.split("/").some((part) => !part || part === "." || part === "..")) {
      throw new Error("Invalid selection");
    }
    files.push(new File([new Uint8Array(data, offset, size)], name));
    offset += size;
  }
  if (files.length === 0) throw new Error("Empty selection");
  return files;
}
