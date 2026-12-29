import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";

import { WebdavSyncSection } from "@/components/settings/WebdavSyncSection";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}));

// Web 只有 WebDAV 同步，没有上游的同步方式选择和 S3
it("names the preset in WebDAV settings", () => {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <WebdavSyncSection />
    </QueryClientProvider>,
  );

  expect(
    screen.getByRole("combobox", {
      name: "settings.webdavSync.presets.label",
    }),
  ).toHaveTextContent("settings.webdavSync.presets.custom");
});
