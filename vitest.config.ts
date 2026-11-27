// ./vitest.config.ts
/**
 * Vitest configuration for isolated frontend behavior tests and coverage.
 * Run `npm run test:frontend` for fast tests or `npm run test:frontend:coverage`
 * for the release-gate report; covers maintained pure selectors and the real React update hook.
 */

import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  test: {
    include: ["src/**/*.{test,spec}.{ts,tsx}"],
    coverage: {
      provider: "v8",
      reporter: ["text", "json-summary"],
      include: ["src/utils/**/*.ts", "src/hooks/useUpdates.ts"],
      exclude: ["**/*.{test,spec}.{ts,tsx}"],
      thresholds: {
        lines: 80,
        functions: 80,
        statements: 80,
        branches: 70,
        "src/utils/updates.ts": {
          lines: 100,
          functions: 100,
          statements: 100,
          branches: 100,
        },
      },
    },
  },
});
