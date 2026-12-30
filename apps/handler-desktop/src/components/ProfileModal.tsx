import React, { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Camera, Check, Trash2, User, X } from "lucide-react";
import { saveUserProfile } from "../api/bridge";
import type { UserProfileDto } from "../types/handler";

interface ProfileModalProps {
  open: boolean;
  profile: UserProfileDto;
  onClose: () => void;
  onProfileSaved: (profile: UserProfileDto) => void;
  onStatusToast: (msg: string) => void;
}

/** Center-crops and compresses any chosen local image into a crisp 256×256 PNG data URL. */
async function cropImageTo256Png(file: File): Promise<string> {
  const dataUrl = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ""));
    reader.onerror = () => reject(reader.error ?? new Error("读取图片失败"));
    reader.readAsDataURL(file);
  });

  const img = await new Promise<HTMLImageElement>((resolve, reject) => {
    const el = new Image();
    el.onload = () => resolve(el);
    el.onerror = () => reject(new Error("无法解码所选图片"));
    el.src = dataUrl;
  });

  const size = 256;
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("Canvas 2D 上下文不可用");

  const minSide = Math.min(img.naturalWidth || img.width, img.naturalHeight || img.height);
  const sx = ((img.naturalWidth || img.width) - minSide) / 2;
  const sy = ((img.naturalHeight || img.height) - minSide) / 2;
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(img, sx, sy, minSide, minSide, 0, 0, size, size);
  return canvas.toDataURL("image/png");
}

export const ProfileModal: React.FC<ProfileModalProps> = ({
  open,
  profile,
  onClose,
  onProfileSaved,
  onStatusToast,
}) => {
  const [nickname, setNickname] = useState(profile.nickname);
  const [avatarUrl, setAvatarUrl] = useState<string | null>(profile.avatar_data_url ?? null);
  const [saving, setSaving] = useState(false);
  const fileInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) {
      setNickname(profile.nickname);
      setAvatarUrl(profile.avatar_data_url ?? null);
    }
  }, [open, profile.nickname, profile.avatar_data_url]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open) return null;

  const handleSelectAvatar = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const png256 = await cropImageTo256Png(file);
      setAvatarUrl(png256);
    } catch (err) {
      onStatusToast(`头像处理失败: ${String(err)}`);
    } finally {
      if (fileInputRef.current) fileInputRef.current.value = "";
    }
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      const saved = await saveUserProfile(nickname.trim() || "Operator", avatarUrl ?? "");
      onProfileSaved(saved);
      onStatusToast(`个人资料已同步为「${saved.nickname}」`);
      onClose();
    } catch (err) {
      onStatusToast(`保存个人资料失败: ${String(err)}`);
    } finally {
      setSaving(false);
    }
  };

  const initial = (nickname.trim() || "O").slice(0, 1).toUpperCase();

  return createPortal(
    <div
      className="fixed inset-0 z-[260] flex items-center justify-center bg-black/60 backdrop-blur-[2px] p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        className="w-full max-w-md rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-strong)] shadow-2xl overflow-hidden animate-popover-in"
        onMouseDown={(e) => e.stopPropagation()}
      >
        <div className="h-12 px-5 border-b border-[var(--border-subtle)] bg-[var(--bg-rail)]/60 flex items-center justify-between">
          <div className="flex items-center gap-2 text-[14px] font-medium text-[var(--text-primary)]">
            <User className="w-4 h-4 text-[var(--text-secondary)] stroke-[1.75]" />
            <span>个人资料</span>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-6 space-y-5">
          {/* Circular Avatar Picker (256x256 PNG persisted to ~/.handler/profile/avatar.png) */}
          <div className="flex flex-col items-center gap-3">
            <div className="relative group">
              <button
                type="button"
                onClick={() => fileInputRef.current?.click()}
                className="w-24 h-24 rounded-full overflow-hidden border-2 border-[var(--border-strong)] bg-[var(--bg-canvas)] flex items-center justify-center shadow-lg transition hover:scale-[1.02]"
                title="点击上传并自动裁剪为 256×256 PNG"
              >
                {avatarUrl ? (
                  <img
                    src={avatarUrl}
                    alt={nickname || "Operator"}
                    className="w-full h-full object-cover"
                  />
                ) : (
                  <span className="text-3xl font-bold text-[var(--text-primary)]">
                    {initial}
                  </span>
                )}
                <div className="absolute inset-0 bg-black/45 opacity-0 group-hover:opacity-100 transition flex items-center justify-center">
                  <Camera className="w-5 h-5 text-white" />
                </div>
              </button>
              {avatarUrl && (
                <button
                  type="button"
                  onClick={() => setAvatarUrl(null)}
                  className="absolute -right-1 -bottom-1 p-1.5 rounded-full bg-[var(--bg-popover)] border border-[var(--border-strong)] text-[var(--text-muted)] hover:text-rose-400 shadow transition"
                  title="移除头像"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              )}
            </div>
            <input
              ref={fileInputRef}
              type="file"
              accept="image/*"
              className="hidden"
              onChange={(e) => void handleSelectAvatar(e)}
            />
            <span className="text-[11px] text-[var(--text-muted)]">
              点击头像选择本地图片（自动居中裁剪为 256×256 PNG 并持久化）
            </span>
          </div>

          {/* Nickname */}
          <div className="space-y-1.5">
            <label className="text-xs font-medium text-[var(--text-secondary)]">
              昵称 / Operator 代号
            </label>
            <input
              type="text"
              value={nickname}
              onChange={(e) => setNickname(e.target.value)}
              maxLength={48}
              placeholder="例如 RockeyRoc"
              className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-sm text-[var(--text-primary)] focus:outline-none focus:border-[var(--border-strong)]"
            />
            <p className="text-[11px] text-[var(--text-muted)] leading-relaxed">
              全端自动同步至欢迎语、主机最近活动、项目创建者、对话用户头像以及局域网红队 Operator 身份。
            </p>
          </div>
        </div>

        <div className="px-5 py-3.5 border-t border-[var(--border-subtle)] bg-[var(--bg-rail)]/40 flex items-center justify-end gap-2">
          <button
            type="button"
            onClick={onClose}
            className="px-4 py-1.5 rounded-full text-xs text-[var(--text-secondary)] hover:bg-[var(--bg-card)] transition"
          >
            取消
          </button>
          <button
            type="button"
            disabled={saving}
            onClick={() => void handleSave()}
            className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium hover:opacity-90 disabled:opacity-50 transition"
          >
            <Check className="w-3.5 h-3.5" />
            <span>{saving ? "保存中..." : "保存并同步"}</span>
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
};
