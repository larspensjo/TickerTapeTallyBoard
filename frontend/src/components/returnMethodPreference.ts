import type { ReturnMethod } from "../api/types";

export const RETURN_METHOD_KEY = "gains.returnMethod";

export function parseReturnMethod(_raw: string | null): ReturnMethod {
  throw new Error("not implemented");
}

export function loadReturnMethod(): ReturnMethod {
  throw new Error("not implemented");
}

export function saveReturnMethod(_method: ReturnMethod): void {
  throw new Error("not implemented");
}
