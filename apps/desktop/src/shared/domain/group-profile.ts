/**
 * Group profile validation and canonical group ID helpers (#332).
 */

export function normalizeGroupName(raw: string): string {
  return raw.trim().replace(/\s+/g, " ");
}

export function validateGroupName(
  raw: string,
  currentName: string,
): {
  valid: boolean;
  normalized: string;
  error: string | null;
} {
  const normalized = normalizeGroupName(raw);
  if (!normalized) {
    return { valid: false, normalized, error: "Tên nhóm không được để trống." };
  }
  if (normalized.length > 100) {
    return { valid: false, normalized, error: "Tên nhóm tối đa 100 ký tự." };
  }
  if (normalized === normalizeGroupName(currentName)) {
    return { valid: false, normalized, error: null };
  }
  return { valid: true, normalized, error: null };
}

export function canManageGroupProfile(role: string): boolean {
  return role === "owner" || role === "admin";
}
