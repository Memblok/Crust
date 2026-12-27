import { defineConfig, devices } from '@playwright/test';

export default defineConfig({
  testDir: './tests',
  // file:// origin shares localStorage across pages; run serially so the
  // session store cannot leak between tests
  fullyParallel: false,
  reporter: 'html',
  use: {
    trace: 'on-first-retry',
  },
  projects: [
    {
      name: 'chromium',
      use: { ...devices['Desktop Chrome'] },
    },
  ],
});
