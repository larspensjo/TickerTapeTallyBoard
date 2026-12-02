import { describe, expect, it, vi } from "vitest";
import { changeConfirmation } from "../components/importPreviewViewModel";
import { refreshPreview } from "../test/importPreview";
import {
  ignoreSecurity,
  importCommitPath,
  importPreviewPath,
  unignoreSecurity,
} from "./queries";

function query(path: string) {
  return new URL(path, "http://localhost").searchParams;
}

describe("import request builders", () => {
  // Red until the import ignore list lands: request builders throw not implemented.
  it.fails("ignore uses PUT with name; un-ignore uses DELETE; ISIN encoded", async () => {
    // Delimiters exercise URI encoding before the server validates the ISIN.
    const isin = "US0000000001 /?";
    const name = "Birch Index Fund";
    const saved = { isin: "US0000000001", name, ignored_on: "2026-10-10" };
    const fetchImport = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(Response.json(saved))
      .mockResolvedValueOnce(Response.json({ removed: true }));
    vi.stubGlobal("fetch", fetchImport);

    try {
      expect(await ignoreSecurity({ isin, name })).toEqual(saved);
      expect(await unignoreSecurity(isin)).toEqual({ removed: true });
      const path = "/api/import/avanza/ignore-list/US0000000001%20%2F%3F";
      expect(fetchImport).toHaveBeenNthCalledWith(
        1,
        path,
        expect.objectContaining({
          method: "PUT",
          body: JSON.stringify({ name }),
        }),
      );
      expect(fetchImport).toHaveBeenNthCalledWith(
        2,
        path,
        expect.objectContaining({
          method: "DELETE",
          body: undefined,
        }),
      );
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("commit sends the preview's excluded set", () => {
    const path = importCommitPath({
      source: "avanza",
      allowDuplicate: false,
      preview: { excluded: ["sto:alpha", "sto:fictional-fund"] },
      selected: {
        "sto:fictional-fund": false,
        "sto:example": true,
        "sto:alpha": true,
      },
    });
    expect(query(path).get("exclude")).toBe("sto:alpha,sto:fictional-fund");
  });

  it("preview sends exclude and mode; commit sends confirm_changes when allowed", () => {
    const initial = query(importPreviewPath({ source: "avanza" }));
    expect(initial.has("exclude")).toBe(false);
    expect(initial.has("mode")).toBe(false);

    const refresh = query(
      importPreviewPath({
        source: "avanza",
        mode: "refresh",
        exclude: ["sto:alpha", "sto:fictional-fund"],
      }),
    );
    expect(refresh.get("exclude")).toBe("sto:alpha,sto:fictional-fund");
    expect(refresh.get("mode")).toBe("refresh");

    const append = query(
      importPreviewPath({ source: "avanza", mode: "append", exclude: [] }),
    );
    expect(append.get("exclude")).toBe("");
    expect(append.get("mode")).toBe("append");

    function commit(confirmChanges: string | undefined) {
      return query(
        importCommitPath({
          source: "avanza",
          allowDuplicate: false,
          preview: { excluded: [] },
          selected: {},
          mode: "replace",
          replaceBatchId: 7,
          confirmChanges,
        }),
      );
    }

    const required = refreshPreview({
      change_token: "removals",
      requires_removal_tick: true,
    });
    const noTick = refreshPreview({ change_token: "re-dates" });
    const confirmed = commit(changeConfirmation(required, true));
    expect(confirmed.get("mode")).toBe("replace");
    expect(confirmed.get("replace_batch_id")).toBe("7");
    expect(confirmed.get("confirm_changes")).toBe("removals");
    expect(
      commit(changeConfirmation(required, false)).has("confirm_changes"),
    ).toBe(false);
    expect(
      commit(changeConfirmation(noTick, false)).get("confirm_changes"),
    ).toBe("re-dates");
    expect(
      commit(changeConfirmation(refreshPreview(), true)).has("confirm_changes"),
    ).toBe(false);
  });
});
