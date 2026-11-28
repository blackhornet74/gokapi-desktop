const MAX_UPLOAD_LIMIT = 100_000;

export function clampUploadLimit(value: string | number): number {
  const parsed = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(parsed)) return 0;
  return Math.min(MAX_UPLOAD_LIMIT, Math.max(0, Math.trunc(parsed)));
}
