// ./vitest.config.ts
/**
 * Vitest configuration for isolated frontend behavior tests and coverage.
 * Run `npm run test:frontend` for fast tests or `npm run test:frontend:coverage`
 * for the release-gate report; covers the maintained pure helpers in src/utils.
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
      include: ["src/utils/**/*.ts"],
      exclude: ["**/*.{test,spec}.{ts,tsx}"],
      thresholds: {
        lines: 80,
        functions: 80,
        statements: 80,
        branches: 70,
      },
    },
  },
});
