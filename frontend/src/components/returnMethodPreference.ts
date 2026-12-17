import type { ReturnMethod } from "../api/types";
import { loadRawSetting, saveRawSetting } from "./persistence";

export const RETURN_METHOD_KEY = "gains.returnMethod";

export function parseReturnMethod(raw: string | null): ReturnMethod {
  return raw === "simple" || raw === "modified_dietz" ? raw : "xirr";
}

export function loadReturnMethod(): ReturnMethod {
  return loadRawSetting(RETURN_METHOD_KEY, parseReturnMethod);
}

export function saveReturnMethod(method: ReturnMethod): void {
  saveRawSetting(RETURN_METHOD_KEY, method);
}
