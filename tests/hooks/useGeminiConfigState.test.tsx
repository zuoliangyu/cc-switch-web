import { act, renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { useGeminiConfigState } from "@/components/providers/forms/hooks/useGeminiConfigState";

describe("Gemini and Antigravity base URL input", () => {
  it("preserves slashes while typing a base URL character by character", () => {
    const { result } = renderHook(() =>
      useGeminiConfigState({ preferConfigModel: true }),
    );
    const fullUrl = "https://api.example.com/v1/";
    for (const ch of fullUrl) {
      act(() =>
        result.current.handleGeminiBaseUrlChange(
          result.current.geminiBaseUrl + ch,
        ),
      );
    }
    expect(result.current.geminiBaseUrl).toBe(fullUrl);
    expect(result.current.geminiEnv).toContain(
      `GOOGLE_GEMINI_BASE_URL=${fullUrl}`,
    );
  });
});
