import {
  finalizeChunkedAttachment,
  uploadAttachmentChunk,
  uploadComposerAttachment,
} from "../api/bridge";
import type { ChatAttachmentItem } from "../types/handler";

const CHUNK_THRESHOLD_BYTES = 4 * 1024 * 1024; // >4 MiB uses 2 MiB streaming chunks
const CHUNK_SIZE_BYTES = 2 * 1024 * 1024;

export function isExternalFileDrag(dt: DataTransfer | null | undefined): boolean {
  if (!dt) return false;
  if (dt.types && Array.from(dt.types).includes("Files")) return true;
  if (dt.files && dt.files.length > 0) return true;
  return false;
}

export function blobToBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = typeof reader.result === "string" ? reader.result : "";
      const comma = result.indexOf(",");
      resolve(comma >= 0 ? result.slice(comma + 1) : result);
    };
    reader.onerror = () => reject(reader.error || new Error("读取文件失败"));
    reader.readAsDataURL(blob);
  });
}

/**
 * Extracts all dropped files from an HTML5 DataTransfer, recursively traversing
 * dropped directories via `webkitGetAsEntry()` (up to 50 files).
 */
export async function extractFilesFromDataTransfer(
  dt: DataTransfer | null | undefined,
  maxFiles = 50,
): Promise<File[]> {
  if (!dt) return [];
  const results: File[] = [];

  const readEntry = async (entry: FileSystemEntry | null): Promise<void> => {
    if (!entry || results.length >= maxFiles) return;
    if (entry.isFile) {
      const fileEntry = entry as FileSystemFileEntry;
      await new Promise<void>((resolve) => {
        fileEntry.file(
          (f) => {
            if (results.length < maxFiles) results.push(f);
            resolve();
          },
          () => resolve(),
        );
      });
      return;
    }
    if (entry.isDirectory) {
      const name = entry.name;
      if (
        name.startsWith(".") ||
        name === "node_modules" ||
        name === "target" ||
        name === "__pycache__"
      ) {
        return;
      }
      const dirReader = (entry as FileSystemDirectoryEntry).createReader();
      const readBatch = (): Promise<FileSystemEntry[]> =>
        new Promise((resolve) => {
          dirReader.readEntries(
            (entries) => resolve(entries),
            () => resolve([]),
          );
        });
      while (results.length < maxFiles) {
        const batch = await readBatch();
        if (batch.length === 0) break;
        for (const child of batch) {
          if (results.length >= maxFiles) break;
          await readEntry(child);
        }
      }
    }
  };

  if (dt.items && dt.items.length > 0) {
    const entries: FileSystemEntry[] = [];
    for (const item of Array.from(dt.items)) {
      if (item.kind !== "file") continue;
      const entry =
        typeof (item as unknown as { webkitGetAsEntry?: () => FileSystemEntry | null })
          .webkitGetAsEntry === "function"
          ? (
              item as unknown as { webkitGetAsEntry: () => FileSystemEntry | null }
            ).webkitGetAsEntry()
          : null;
      if (entry) {
        entries.push(entry);
      } else {
        const f = item.getAsFile();
        if (f && results.length < maxFiles) results.push(f);
      }
    }
    for (const ent of entries) {
      if (results.length >= maxFiles) break;
      await readEntry(ent);
    }
  }

  if (results.length === 0 && dt.files && dt.files.length > 0) {
    for (const f of Array.from(dt.files)) {
      if (results.length >= maxFiles) break;
      results.push(f);
    }
  }

  return results;
}

/**
 * Smart browser File upload:
 * - <= 4 MiB: single-shot base64 IPC (`uploadComposerAttachment`)
 * - > 4 MiB: 2 MiB chunked streaming upload (`uploadAttachmentChunk` + `finalizeChunkedAttachment`)
 *   so arbitrarily large files never blow up WebView2's JS heap!
 */
export async function uploadBrowserFileSmart(
  workspacePath: string | null,
  file: File,
): Promise<ChatAttachmentItem> {
  if (file.size <= CHUNK_THRESHOLD_BYTES) {
    const b64 = await blobToBase64(file);
    return uploadComposerAttachment(workspacePath, file.name, b64);
  }
  const uploadId = `up_${Date.now().toString(36)}_${Math.random().toString(16).slice(2, 10)}`;
  let offset = 0;
  let chunkIndex = 0;
  while (offset < file.size) {
    const slice = file.slice(offset, Math.min(offset + CHUNK_SIZE_BYTES, file.size));
    const b64 = await blobToBase64(slice);
    await uploadAttachmentChunk(uploadId, chunkIndex, b64);
    offset += CHUNK_SIZE_BYTES;
    chunkIndex += 1;
  }
  return finalizeChunkedAttachment(uploadId, workspacePath, file.name);
}
