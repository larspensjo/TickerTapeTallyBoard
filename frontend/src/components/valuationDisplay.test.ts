import { describe, expect, it } from "vitest";
import {
  availabilityNumber,
  availabilitySortValues,
  formatCompactAmount,
  formatExchangeRate,
  formatGroupedNumber,
  formatUnitPrice,
  isAvailable,
  parseFiniteNumber,
  reasonLabel,
  signedTone,
  unavailableChipLabel,
} from "./valuationDisplay";

describe("isAvailable", () => {
  it("returns true for an available value", () => {
    expect(isAvailable({ status: "available", value: "123" })).toBe(true);
  });

  it("returns false for an unavailable value", () => {
    expect(isAvailable({ status: "unavailable", reasons: ["missing"] })).toBe(
      false,
    );
  });

  it("returns false for undefined", () => {
    expect(isAvailable(undefined)).toBe(false);
  });
});

describe("availabilityNumber", () => {
  it("returns the parsed number for an available finite value", () => {
    expect(availabilityNumber({ status: "available", value: "1234.5" })).toBe(
      1234.5,
    );
    expect(availabilityNumber({ status: "available", value: "-42" })).toBe(-42);
    expect(availabilityNumber({ status: "available", value: "0" })).toBe(0);
  });

  it("returns -Infinity for unavailable", () => {
    expect(availabilityNumber({ status: "unavailable", reasons: ["x"] })).toBe(
      Number.NEGATIVE_INFINITY,
    );
  });

  it("returns -Infinity for an available non-finite value", () => {
    expect(
      availabilityNumber({ status: "available", value: "not-a-number" }),
    ).toBe(Number.NEGATIVE_INFINITY);
  });
});

describe("availabilitySortValues", () => {
  it("sorts smaller values before larger", () => {
    const small = { status: "available" as const, value: "10" };
    const large = { status: "available" as const, value: "100" };
    expect(availabilitySortValues(small, large)).toBeLessThan(0);
    expect(availabilitySortValues(large, small)).toBeGreaterThan(0);
  });

  it("sorts unavailable values below available ones", () => {
    const unavailable = {
      status: "unavailable" as const,
      reasons: ["missing"],
    };
    const available = { status: "available" as const, value: "1" };
    expect(availabilitySortValues(unavailable, available)).toBeLessThan(0);
    expect(availabilitySortValues(available, unavailable)).toBeGreaterThan(0);
  });

  it("returns 0 for equal values", () => {
    const a = { status: "available" as const, value: "5" };
    const b = { status: "available" as const, value: "5" };
    expect(availabilitySortValues(a, b)).toBe(0);
  });
});

describe("signedTone", () => {
  it("classifies sign", () => {
    expect(signedTone("1")).toBe("up");
    expect(signedTone("-1")).toBe("down");
    expect(signedTone("0")).toBe("flat");
    expect(signedTone("nope")).toBe("flat");
  });

  it("returns flat for non-finite values", () => {
    expect(signedTone("Infinity")).toBe("flat");
    expect(signedTone("-Infinity")).toBe("flat");
  });
});

describe("formatGroupedNumber", () => {
  it("groups thousands with commas and passes through non-numerics", () => {
    expect(formatGroupedNumber("1234567.89")).toBe("1,234,567.89");
    expect(formatGroupedNumber("-1234.5")).toBe("-1,234.5");
    expect(formatGroupedNumber("n/a")).toBe("n/a");
  });

  it("groups integer strings without a fractional part", () => {
    expect(formatGroupedNumber("1000")).toBe("1,000");
    expect(formatGroupedNumber("999")).toBe("999");
  });

  it("accepts number inputs", () => {
    expect(formatGroupedNumber(1234)).toBe("1,234");
    expect(formatGroupedNumber(-5000)).toBe("-5,000");
  });
});

describe("formatUnitPrice", () => {
  it("limits high-priced quotes to cents", () => {
    expect(formatUnitPrice("168.716301")).toBe("168.72");
    expect(formatUnitPrice("170.276579")).toBe("170.28");
    expect(formatUnitPrice("184.933788")).toBe("184.93");
  });

  it("retains relevant precision for lower and very small prices", () => {
    expect(formatUnitPrice("1.2345")).toBe("1.2345");
    expect(formatUnitPrice("0.939325")).toBe("0.9393");
    expect(formatUnitPrice("0.00123456")).toBe("0.001235");
  });

  it("regroups a value that rounds across a magnitude boundary", () => {
    expect(formatUnitPrice("99.99999")).toBe("100.00");
    expect(formatUnitPrice("1234.5678")).toBe("1,234.57");
  });

  it("passes non-numeric values through", () => {
    expect(formatUnitPrice("n/a")).toBe("n/a");
  });
});

describe("formatExchangeRate", () => {
  it("uses four decimals regardless of quote magnitude", () => {
    expect(formatExchangeRate("10.154321")).toBe("10.1543");
    expect(formatExchangeRate("1.2345")).toBe("1.2345");
  });
});

describe("formatCompactAmount", () => {
  it.each([
    ["999.99", "999.99"],
    ["1000", "1.0k"],
    ["999999", "1000.0k"],
    ["1000000", "1.0M"],
    ["999999999", "1000.0M"],
    ["1000000000", "1.0B"],
    ["565871000.0", "565.9M"],
    ["1.23e11", "123.0B"],
    ["-12300000", "-12.3M"],
    ["-1000", "-1.0k"],
    ["-1000000000", "-1.0B"],
    ["0.0", "0"],
    ["-0.0", "0"],
    ["42.0", "42"],
    ["999.000", "999"],
    ["1.22", "1.22"],
    ["1.2345", "1.2345"],
    ["-0.5", "-0.5"],
    ["0.00123456", "0.001235"],
    ["168.716301", "168.72"],
  ])("formats %s as %s", (input, expected) => {
    expect(formatCompactAmount(input)).toBe(expected);
  });
});

describe("parseFiniteNumber", () => {
  it("parses finite strings and numbers", () => {
    expect(parseFiniteNumber("12.5")).toBe(12.5);
    expect(parseFiniteNumber(7)).toBe(7);
    expect(parseFiniteNumber("-3.14")).toBe(-3.14);
  });

  it("returns null for non-numeric strings and infinite values", () => {
    expect(parseFiniteNumber("nope")).toBeNull();
    expect(parseFiniteNumber(Number.POSITIVE_INFINITY)).toBeNull();
    expect(parseFiniteNumber(Number.NEGATIVE_INFINITY)).toBeNull();
  });

  it("returns 0 for empty string (Number('') === 0, which is finite)", () => {
    expect(parseFiniteNumber("")).toBe(0);
  });
});

describe("reasonLabel", () => {
  it("reasonLabel names a sub-unit price", () => {
    expect(reasonLabel("price_in_subunit_currency")).toBe(
      "The price source quotes this listing in a sub-unit such as pence; converting it is not supported yet.",
    );
  });

  it("uses the polished label for a source mismatch", () => {
    expect(reasonLabel("previous_close_source_mismatch")).toBe(
      "Day change unavailable across sources",
    );
  });
});

describe("unavailableChipLabel", () => {
  it('unavailableChipLabel keeps "Valuation missing" for other reasons', () => {
    expect(unavailableChipLabel(["missing_price"])).toBe("Valuation missing");
  });
});
