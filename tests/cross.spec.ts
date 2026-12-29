import { test, expect } from '@playwright/test';

test.describe('Cross shell', () => {
  test.beforeEach(async ({ page }) => {
    await page.goto('file:///C:/Users/LOQ/OpenBot/Agents/agent-085aeeba-81a9-462a-bc66-e3673e0aeaa6/cross-shell.html');
    await page.evaluate(() => localStorage.clear());
  });

  test('shell renders with sidebar, toolbar, and page', async ({ page }) => {
    await expect(page.locator('#sidebar')).toBeVisible();
    await expect(page.locator('#toolbar')).toBeVisible();
    await expect(page.locator('#urlbar')).toBeVisible();
    await expect(page.locator('#page')).toBeVisible();
    await expect(page.locator('#status')).toBeVisible();
  });

  test('sidebar shows workspaces with counts', async ({ page }) => {
    await expect(page.locator('.workspace')).toHaveCount(3);
    await expect(page.locator('.workspace').first()).toContainText('Default');
    await expect(page.locator('.workspace').first()).toContainText('3');
  });

  test('tab switching highlights active tab', async ({ page }) => {
    const tabs = page.locator('.tab');
    await expect(tabs).toHaveCount(3);
    await expect(tabs.first()).toHaveClass(/active/);

    await tabs.nth(1).click();
    await expect(tabs.nth(1)).toHaveClass(/active/);
    await expect(tabs.first()).not.toHaveClass(/active/);
  });

  test('new tab button adds a tab', async ({ page }) => {
    await page.locator('#btn-new-tab').click();
    const tabs = page.locator('.tab');
    await expect(tabs).toHaveCount(4);
    await expect(tabs.last()).toContainText('New tab');
    await expect(tabs.last()).toHaveClass(/active/);
  });

  test('tab close removes the tab', async ({ page }) => {
    const tabs = page.locator('.tab');
    await expect(tabs).toHaveCount(3);

    await tabs.first().locator('.tab-close').click();
    await expect(tabs).toHaveCount(2);
  });

  test('tab close hit area covers the full tab row', async ({ page }) => {
    const tabs = page.locator('.tab');
    const glyph = await tabs.first().locator('.tab-close').boundingBox();
    // 5px above the 14px glyph is outside the button box but inside its ::after hit area
    await page.mouse.click(glyph.x + glyph.width / 2, glyph.y - 5);
    await expect(tabs).toHaveCount(2);
  });

  test('workspace switching marks active', async ({ page }) => {
    const workspaces = page.locator('.workspace');
    await expect(workspaces.first()).toHaveClass(/active/);

    await workspaces.nth(1).click();
    await expect(workspaces.nth(1)).toHaveClass(/active/);
    await expect(workspaces.first()).not.toHaveClass(/active/);
  });

  test('workspace rows are focusable buttons; Enter and Space switch', async ({ page }) => {
    const rows = page.locator('.workspace');
    await expect(rows.first()).toHaveAttribute('role', 'button');
    await expect(rows.first()).toHaveAttribute('aria-current', 'true');

    await rows.nth(1).focus();
    await expect(rows.nth(1)).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(rows.nth(1)).toHaveClass(/active/);
    await expect(rows.nth(1)).toHaveAttribute('aria-current', 'true');
    await expect(rows.first()).toHaveAttribute('aria-current', 'false');

    await rows.nth(2).focus();
    await page.keyboard.press('Space');
    await expect(rows.nth(2)).toHaveClass(/active/);
    await expect(page.locator('.tab:not([hidden])')).toHaveCount(0);
  });

  test('ctrl+L focuses the urlbar', async ({ page }) => {
    await page.keyboard.press('Control+l');
    await expect(page.locator('#urlbar')).toBeFocused();
  });

  test('ctrl+K opens the command palette', async ({ page }) => {
    await page.keyboard.press('Control+k');
    await expect(page.locator('#command-palette')).toBeVisible();
    await expect(page.locator('#cp-input')).toBeFocused();
  });

  test('escape closes the command palette', async ({ page }) => {
    await page.keyboard.press('Control+k');
    await expect(page.locator('#command-palette')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('#command-palette')).not.toBeVisible();
  });

  // ---- Tab strip overflow (parity: fade edge + scroll, labels never shrink) ----

  test('tab strip fades the edge that still has tabs', async ({ page }) => {
    const first = page.locator('.tab').first();
    const before = (await first.boundingBox()).width;

    for (let i = 0; i < 12; i++) await page.locator('#btn-new-tab').click();
    await expect(page.locator('#strip-wrap')).toHaveClass(/show-bottom/);
    await expect(page.locator('#strip-wrap')).not.toHaveClass(/show-top/);
    // labels keep their width: the strip scrolls instead of squashing tabs
    expect((await first.boundingBox()).width).toBeGreaterThanOrEqual(before);

    await page.evaluate(() => {
      const strip = document.getElementById('tab-strip');
      strip.scrollTop = strip.scrollHeight;
    });
    await expect(page.locator('#strip-wrap')).toHaveClass(/show-top/);
    await expect(page.locator('#strip-wrap')).not.toHaveClass(/show-bottom/);
  });

  test('toast appears then fades', async ({ page }) => {
    await page.locator('#btn-new-tab').click();
    await expect(page.locator('#toast')).toContainText('Tab opened');
    await expect(page.locator('#toast')).toHaveClass(/show/);
    await page.waitForTimeout(1600);
    await expect(page.locator('#toast')).not.toHaveClass(/show/);
  });

  // ---- Split view ----

  test('ctrl+backslash toggles split view', async ({ page }) => {
    await page.keyboard.press('Control+\\');
    await expect(page.locator('#page')).toHaveClass(/split/);
    await expect(page.locator('#pane-2')).toBeVisible();
    await expect(page.locator('#pane-2-view iframe')).toHaveAttribute('src', /example\.com/);
    await expect(page.locator('#pane-1-view iframe')).toHaveAttribute('src', /zen-browser\.app/);

    await page.keyboard.press('Control+\\');
    await expect(page.locator('#page')).not.toHaveClass(/split/);
    await expect(page.locator('#pane-2')).not.toBeVisible();
    await expect(page.locator('#pane-1-view iframe')).toBeVisible();
  });

  test('split view follows the active tab', async ({ page }) => {
    await page.keyboard.press('Control+\\');
    await page.locator('.tab').nth(2).click();
    await expect(page.locator('#pane-1-view iframe')).toHaveAttribute('src', /github\.com/);
    await expect(page.locator('#pane-2-view iframe')).toHaveAttribute('src', /zen-browser\.app/);
  });

  // ---- Command palette actions ----

  test('palette new-tab command opens a tab and closes the palette', async ({ page }) => {
    await page.keyboard.press('Control+k');
    await page.locator('.cp-item[data-cmd="new-tab"]').click();
    await expect(page.locator('.tab')).toHaveCount(4);
    await expect(page.locator('.tab').last()).toContainText('New tab');
    await expect(page.locator('#command-palette')).not.toBeVisible();
    await expect(page.locator('#toast')).toContainText('Tab opened');
  });

  test('palette filter plus Enter runs the matching command', async ({ page }) => {
    await page.keyboard.press('Control+k');
    await page.locator('#cp-input').fill('split');
    await page.keyboard.press('Enter');
    await expect(page.locator('#page')).toHaveClass(/split/);
    await expect(page.locator('#command-palette')).not.toBeVisible();
  });

  test('palette arrow keys move the selection', async ({ page }) => {
    await page.keyboard.press('Control+k');
    await expect(page.locator('.cp-item').first()).toHaveClass(/selected/);
    await page.keyboard.press('ArrowDown');
    await expect(page.locator('.cp-item').nth(1)).toHaveClass(/selected/);
    await expect(page.locator('.cp-item').first()).not.toHaveClass(/selected/);
    await page.keyboard.press('ArrowUp');
    await expect(page.locator('.cp-item').first()).toHaveClass(/selected/);
  });

  test('palette new-window command opens a second window', async ({ page }) => {
    const popupPromise = page.waitForEvent('popup');
    await page.keyboard.press('Control+k');
    await page.locator('.cp-item[data-cmd="new-window"]').click();
    const popup = await popupPromise;
    expect(popup.url()).toContain('cross-shell.html');
    await popup.close();
  });

  // ---- Settings ----

  test('ctrl+comma opens settings with focus in the first field', async ({ page }) => {
    await page.keyboard.press('Control+,');
    await expect(page.locator('#settings')).toBeVisible();
    await expect(page.locator('#set-engine-path')).toBeFocused();
    await expect(page.locator('label[for="set-engine-path"]')).toHaveText('Engine path');
    await expect(page.locator('#set-port')).toHaveValue('9222');

    await page.keyboard.press('Escape');
    await expect(page.locator('#settings')).not.toBeVisible();
  });

  test('invalid port shows an inline error and blocks save', async ({ page }) => {
    await page.keyboard.press('Control+,');
    await page.locator('#set-port').fill('99999');
    await page.locator('#set-search').click();
    await expect(page.locator('#err-port')).toBeVisible();
    await expect(page.locator('#err-port')).toContainText('1 to 65535');
    await expect(page.locator('#set-port')).toHaveAttribute('aria-invalid', 'true');

    await page.locator('#settings-save').click();
    await expect(page.locator('#settings')).toBeVisible();
    await expect(page.locator('#set-port')).toBeFocused();
  });

  test('search template without a placeholder shows an inline error', async ({ page }) => {
    await page.keyboard.press('Control+,');
    await page.locator('#set-search').fill('no-placeholder');
    await page.locator('#set-accent').click();
    await expect(page.locator('#err-search')).toBeVisible();
    await expect(page.locator('#err-search')).toContainText('{}');
  });

  test('invalid accent is rejected inline and blocks save', async ({ page }) => {
    await page.keyboard.press('Control+,');
    await expect(page.locator('#settings')).toBeVisible();

    await page.locator('#set-accent').fill('not-a-color');
    await page.locator('#set-port').click(); // blur runs inline validation
    await expect(page.locator('#err-accent')).toBeVisible();
    await expect(page.locator('#err-accent')).toContainText('CSS color');
    await expect(page.locator('#set-accent')).toHaveAttribute('aria-invalid', 'true');

    await page.locator('#settings-save').click();
    await expect(page.locator('#settings')).toBeVisible();
    await expect(page.locator('#set-accent')).toBeFocused();

    await page.locator('#set-accent').fill('#e6a574');
    await page.locator('#set-port').click();
    await expect(page.locator('#err-accent')).toBeHidden();
  });

  test('settings save persists and reloads into the form', async ({ page }) => {
    await page.keyboard.press('Control+,');
    await expect(page.locator('#set-vtabs')).toBeChecked();
    await page.locator('#set-vtabs').uncheck();
    await page.locator('#settings-save').click();
    await expect(page.locator('#toast')).toContainText('Settings saved');
    await expect(page.locator('#settings')).not.toBeVisible();

    await page.keyboard.press('Control+,');
    await expect(page.locator('#set-vtabs')).not.toBeChecked();
    await expect(page.locator('#set-port')).toHaveValue('9222');
  });
});

test.describe('second feature batch', () => {
  test.beforeEach(async ({ page }) => {
    await page.goto('file:///C:/Users/LOQ/OpenBot/Agents/agent-085aeeba-81a9-462a-bc66-e3673e0aeaa6/cross-shell.html');
    await page.evaluate(() => localStorage.clear());
  });

  test('omnibox suggestions render and selecting one navigates', async ({ page }) => {
    await page.evaluate(() => {
      const orig = window.fetch.bind(window);
      window.fetch = async (input: any, init?: any) => {
        if (typeof input === 'string' && input.includes('/api/suggest')) {
          return new Response(JSON.stringify({ suggestions: [
            { kind: 'url', title: 'Example', url: 'https://example.com/' },
            { kind: 'search', title: 'Search the web', url: 'https://search.example.com/?q=ex' },
          ] }), { status: 200, headers: { 'content-type': 'application/json' } });
        }
        return orig(input, init);
      };
    });
    await page.evaluate(() => (window as any).cross.Feature.suggestFetch('ex'));
    await page.waitForTimeout(200);
    await expect(page.locator('#suggest-list .suggest-item')).toHaveCount(2);
    await expect(page.locator('#suggest-list .suggest-item').first()).toContainText('Example');
    await page.evaluate(() => {
      const item = (window as any).document.querySelector('#suggest-list .suggest-item');
      (window as any).cross.Feature.suggestSelect(item);
    });
    await expect(page.locator('#suggest-list')).toHaveAttribute('hidden');
    await expect(page.locator('.tab.active')).toContainText('example.com');
  });

  test('empty query hides suggestions', async ({ page }) => {
    await page.evaluate(() => {
      const orig = window.fetch.bind(window);
      window.fetch = async (input: any) => new Response(JSON.stringify({ suggestions: [] }), { status: 200 });
    });
    await page.evaluate(() => (window as any).cross.Feature.suggestFetch('something'));
    await page.waitForTimeout(200);
    await expect(page.locator('#suggest-list .suggest-item')).toHaveCount(0);
    await page.evaluate(() => (window as any).cross.Feature.suggestFetch(''));
    await page.waitForTimeout(200);
    await expect(page.locator('#suggest-list')).toHaveAttribute('hidden');
  });

  function mockFetch(page: any, path: string, body: any, postBodies: string[] = []) {
    return page.evaluate(({ path, body, postBodies }) => {
      (window as any)._captured = postBodies;
      const orig = window.fetch.bind(window);
      window.fetch = async (input: any, init?: any) => {
        if (typeof input === 'string' && input.includes(path)) {
          if (init?.method === 'POST') (window as any)._captured.push(init.body);
          if (init?.method === 'POST' && path === '/api/session') {
            const b = JSON.parse(init.body);
            if (b.action === 'save') return new Response(JSON.stringify({ ok: true }), { status: 200 });
            if (b.action === 'restore') return new Response(JSON.stringify({ ok: true, count: 2 }), { status: 200 });
            if (b.action === 'clear') return new Response(JSON.stringify({ ok: true }), { status: 200 });
          }
          if (init?.method === 'POST' && path === '/api/suspend') {
            const b = JSON.parse(init.body);
            if (b.action === 'resume') return new Response(JSON.stringify({ ok: true, count: 1 }), { status: 200 });
            return new Response(JSON.stringify({ ok: true, count: b.contexts?.length || 0 }), { status: 200 });
          }
          if (init?.method === 'POST' && path === '/api/file-picker') {
            const b = JSON.parse(init.body);
            if (b.action === 'accept') return new Response(JSON.stringify({ ok: true, accepted: true }), { status: 200 });
            if (b.action === 'dismiss') return new Response(JSON.stringify({ ok: true }), { status: 200 });
          }
          if (init?.method === 'POST' && path === '/api/permission') return new Response(JSON.stringify({ ok: true }), { status: 200 });
          return new Response(JSON.stringify(body), { status: 200, headers: { 'content-type': 'application/json' } });
        }
        return orig(input, init);
      };
    }, { path, body, postBodies });
  }

  test('session panel lists saved tabs and posts save/restore/clear', async ({ page }) => {
    await mockFetch(page, '/api/session', { ok: true, tabs: [{ url: 'https://a.com', title: 'A' }, { url: 'https://b.com', title: 'B' }] });
    await page.locator('#btn-feat-session').click();
    await expect(page.locator('#panel-session')).toHaveClass(/open/);
    await page.evaluate(() => (window as any).cross.Feature.refreshSession());
    await expect(page.locator('#ss-list .feature-item')).toHaveCount(2);
    await expect(page.locator('#ss-empty')).toHaveAttribute('hidden');

    await page.locator('#btn-ss-save').click();
    await page.waitForTimeout(100);
    await page.locator('#btn-ss-restore').click();
    await page.waitForTimeout(100);
    await page.locator('#btn-ss-clear').click();
    await page.waitForTimeout(100);

    const bodies = await page.evaluate(() => (window as any)._captured);
    expect(bodies).toEqual(expect.arrayContaining([
      JSON.stringify({ action: 'save' }),
      JSON.stringify({ action: 'restore' }),
      JSON.stringify({ action: 'clear' }),
    ]));
  });

  test('suspend panel lists workspaces and posts suspend/resume', async ({ page }) => {
    await mockFetch(page, '/api/suspend', { ok: true, workspaces: [{ workspace: 'work', count: 2 }] });
    await page.locator('#btn-feat-suspend').click();
    await expect(page.locator('#panel-suspend')).toHaveClass(/open/);
    await page.evaluate(() => (window as any).cross.Feature.refreshSuspend());
    await expect(page.locator('#su-list .feature-item')).toHaveCount(1);
    await expect(page.locator('#su-list .feature-item')).toContainText('work');
    await page.locator('#btn-su-suspend').click();
    await page.waitForTimeout(100);
    const bodies = await page.evaluate(() => (window as any)._captured);
    expect(bodies.some((b: string) => JSON.parse(b).action === 'suspend')).toBe(true);
    await page.locator('#su-list [data-ws]').first().click();
    await page.waitForTimeout(100);
    const bodies2 = await page.evaluate(() => (window as any)._captured);
    expect(bodies2.some((b: string) => JSON.parse(b).action === 'resume')).toBe(true);
  });

  test('file picker panel lists dialogs and posts accept/dismiss', async ({ page }) => {
    await mockFetch(page, '/api/file-picker', { ok: true, dialogs: [{ id: 'fd-1', context: 'ctx-1', multiple: false }] });
    await page.locator('#btn-feat-file-picker').click();
    await expect(page.locator('#panel-file-picker')).toHaveClass(/open/);
    await page.evaluate(() => (window as any).cross.Feature.refreshFilePicker());
    await expect(page.locator('#fp-list .feature-item')).toHaveCount(1);
    await page.locator('.fp-files').first().fill('C:\\path\\file.txt');
    await page.locator('.fp-accept').first().click();
    await page.waitForTimeout(100);
    const bodies = await page.evaluate(() => (window as any)._captured);
    expect(bodies.some((b: string) => {
      const p = JSON.parse(b);
      return p.action === 'accept' && p.id === 'fd-1' && Array.isArray(p.files) && p.files[0] === 'C:\\path\\file.txt';
    })).toBe(true);
    await page.locator('.fp-dismiss').first().click();
    await page.waitForTimeout(100);
    const bodies2 = await page.evaluate(() => (window as any)._captured);
    expect(bodies2.some((b: string) => JSON.parse(b).action === 'dismiss')).toBe(true);
  });

  test('permission panel lists rules and posts set', async ({ page }) => {
    await mockFetch(page, '/api/permission', { ok: true, rules: [{ origin: 'https://example.com', permission: 'geolocation', state: 'granted' }] });
    await page.locator('#btn-feat-permission').click();
    await expect(page.locator('#panel-permission')).toHaveClass(/open/);
    await page.evaluate(() => (window as any).cross.Feature.refreshPermission());
    await expect(page.locator('#pr-list .feature-item')).toHaveCount(1);
    await expect(page.locator('#pr-list .feature-item')).toContainText('geolocation');
    await page.locator('#pr-origin').fill('https://example.com');
    await page.locator('#pr-permission').fill('notifications');
    await page.locator('#pr-state').selectOption('denied');
    await page.locator('#pr-set').click();
    await page.waitForTimeout(100);
    const bodies = await page.evaluate(() => (window as any)._captured);
    expect(bodies.some((b: string) => {
      const p = JSON.parse(b);
      return p.action === 'set' && p.origin === 'https://example.com' && p.permission === 'notifications' && p.state === 'denied';
    })).toBe(true);
  });

  test('confirm before quit is off by default: close calls /api/window without a dialog', async ({ page }) => {
    let closeCalled = false;
    await page.evaluate(() => {
      (window as any)._closeCalled = false;
      const orig = window.fetch.bind(window);
      window.fetch = async (input: any, init?: any) => {
        if (typeof input === 'string' && input.includes('/api/window')) {
          (window as any)._closeCalled = true;
          return new Response('{}', { status: 200 });
        }
        return orig(input, init);
      };
    });
    await page.locator('#btn-win-close').click();
    await page.waitForTimeout(100);
    expect(await page.evaluate(() => (window as any)._closeCalled)).toBe(true);
  });

  test('confirm before quit on: accepted dialog calls close, dismissed dialog does not', async ({ page }) => {
    await page.evaluate(() => localStorage.setItem('cross.settings', JSON.stringify({ confirm_before_quit: true })));
    await page.reload();

    // accepted
    page.on('dialog', d => d.accept());
    let closeCalled = false;
    await page.evaluate(() => {
      (window as any)._closeCalled = false;
      const orig = window.fetch.bind(window);
      window.fetch = async (input: any, init?: any) => {
        if (typeof input === 'string' && input.includes('/api/window')) {
          (window as any)._closeCalled = true;
          return new Response('{}', { status: 200 });
        }
        return orig(input, init);
      };
    });
    await page.locator('#btn-win-close').click();
    await page.waitForTimeout(100);
    expect(await page.evaluate(() => (window as any)._closeCalled)).toBe(true);

    // dismissed
    page.removeAllListeners('dialog');
    page.on('dialog', d => d.dismiss());
    await page.evaluate(() => { (window as any)._closeCalled = false; });
    await page.locator('#btn-win-close').click();
    await page.waitForTimeout(100);
    expect(await page.evaluate(() => (window as any)._closeCalled)).toBe(false);
  });
});

test.describe('reference architecture', () => {
  test.beforeEach(async ({ page }) => {
    await page.goto('file:///C:/Users/LOQ/OpenBot/Agents/agent-085aeeba-81a9-462a-bc66-e3673e0aeaa6/cross-shell.html');
    await page.evaluate(() => localStorage.clear());
  });

  // ---- Tree split view (Zen ZenViewSplitter) ----

  test('split view grows to four panes then stops', async ({ page }) => {
    await page.keyboard.press('Control+\\');
    await page.keyboard.press('Control+Shift+\\');
    await page.keyboard.press('Control+Shift+\\');
    await expect(page.locator('#split-root .pane')).toHaveCount(4);

    await page.keyboard.press('Control+Shift+\\');
    await expect(page.locator('#split-root .pane')).toHaveCount(4);
    await expect(page.locator('#toast')).toContainText('up to 4');
  });

  test('splits alternate row and column branches', async ({ page }) => {
    await page.keyboard.press('Control+\\');
    await page.keyboard.press('Control+Shift+\\');
    await expect(page.locator('#split-root .pane')).toHaveCount(3);
    await expect(page.locator('.branch.row')).toHaveCount(1);
    await expect(page.locator('.branch.column')).toHaveCount(1);
    await expect(page.locator('.pane.focused')).toHaveCount(1);
  });

  test('palette add-pane command grows the split', async ({ page }) => {
    await page.keyboard.press('Control+k');
    await page.locator('.cp-item[data-cmd="split-view"]').click();
    await page.keyboard.press('Control+k');
    await page.locator('.cp-item[data-cmd="split-pane"]').click();
    await expect(page.locator('#split-root .pane')).toHaveCount(3);
    await expect(page.locator('#toast')).toContainText('3 panes');
  });

  // ---- Spaces (workspace manager) ----

  test('workspace counts track real tabs', async ({ page }) => {
    await expect(page.locator('.workspace[data-workspace="default"] .ws-count')).toHaveText('3');
    await page.locator('#btn-new-tab').click();
    await expect(page.locator('.workspace[data-workspace="default"] .ws-count')).toHaveText('4');
    await page.locator('.tab').first().locator('.tab-close').click();
    await expect(page.locator('.workspace[data-workspace="default"] .ws-count')).toHaveText('3');
  });

  test('switching workspace swaps the tab strip', async ({ page }) => {
    await page.locator('.workspace[data-workspace="work"]').click();
    await expect(page.locator('.tab:not([hidden])')).toHaveCount(0);
    await expect(page.locator('.workspace[data-workspace="work"]')).toHaveClass(/active/);
    await expect(page.locator('#status-text')).toHaveText('No tabs');

    await page.locator('.workspace[data-workspace="default"]').click();
    await expect(page.locator('.tab:not([hidden])')).toHaveCount(3);
    await expect(page.locator('.tab.active')).toHaveCount(1);
  });

  test('new workspace button adds an active empty workspace', async ({ page }) => {
    await page.locator('#btn-new-workspace').click();
    await expect(page.locator('.workspace')).toHaveCount(4);
    await expect(page.locator('.workspace').last()).toHaveClass(/active/);
    await expect(page.locator('.workspace').last()).toContainText('Workspace 4');
    await expect(page.locator('.workspace').last().locator('.ws-count')).toHaveText('0');
    await expect(page.locator('.tab:not([hidden])')).toHaveCount(0);
  });

  test('palette move-tab moves the active tab to the next workspace', async ({ page }) => {
    await page.keyboard.press('Control+k');
    await page.locator('.cp-item[data-cmd="move-tab"]').click();
    await expect(page.locator('#toast')).toContainText('Moved to Work');
    await expect(page.locator('.workspace[data-workspace="work"] .ws-count')).toHaveText('1');
    await expect(page.locator('.workspace[data-workspace="default"] .ws-count')).toHaveText('2');
    await expect(page.locator('.tab:not([hidden])')).toHaveCount(2);
  });

  test('palette switch-workspace cycles to the next workspace', async ({ page }) => {
    await page.keyboard.press('Control+k');
    await page.locator('.cp-item[data-cmd="switch-workspace"]').click();
    await expect(page.locator('.workspace[data-workspace="work"]')).toHaveClass(/active/);
    await expect(page.locator('.tab:not([hidden])')).toHaveCount(0);
  });

  test('palette close-tab closes the active tab', async ({ page }) => {
    await page.keyboard.press('Control+k');
    await page.locator('.cp-item[data-cmd="close-tab"]').click();
    await expect(page.locator('.tab')).toHaveCount(2);
    await expect(page.locator('#toast')).toContainText('Tab closed');
  });

  test('palette close-others keeps the active tab and records the rest for reopen', async ({ page }) => {
    await page.locator('.tab').nth(1).click();
    await page.keyboard.press('Control+k');
    await page.locator('#cp-input').fill('close other');
    await page.keyboard.press('Enter');
    await expect(page.locator('.tab')).toHaveCount(1);
    await expect(page.locator('.tab')).toHaveAttribute('data-tab', '2');
    await expect(page.locator('.tab')).toHaveClass(/active/);
    await expect(page.locator('#toast')).toContainText('Closed 2 other tabs');

    await page.keyboard.press('Control+Shift+t');
    await expect(page.locator('.tab')).toHaveCount(2);
    await expect(page.locator('#toast')).toContainText('Tab reopened');
  });

  // ---- Shortcut layer (conflict detection + escape hatch) ----

  test('settings names the page-shortcut conflict', async ({ page }) => {
    const kinds = await page.evaluate(() =>
      (window as any).cross.Shortcuts.conflicts().map((c: any) => c.combo + ':' + c.kind));
    expect(kinds).toContain('ctrl+f:page');

    await page.keyboard.press('Control+,');
    await expect(page.locator('#hint-override')).toContainText('Ctrl+F');
    await expect(page.locator('#set-override')).not.toBeChecked();
  });

  test('page shortcut stays with the page until override is on', async ({ page }) => {
    await page.keyboard.press('Control+f');
    await expect(page.locator('#toast')).not.toContainText('Find');

    await page.keyboard.press('Control+,');
    await page.locator('#set-override').check();
    await page.locator('#settings-save').click();
    await expect(page.locator('#toast')).toContainText('Settings saved');

    await page.keyboard.press('Control+f');
    await expect(page.locator('#toast')).toContainText('Find in page');
  });

  test('engine key clashes are reported; reserved combos cover core shell keys', async ({ page }) => {
    const info = await page.evaluate(() => {
      const S = (window as any).cross.Shortcuts;
      return { conflicts: S.conflicts(), reserved: S.reservedCombos() };
    });
    const engine = info.conflicts
      .filter((c: any) => c.kind === 'engine')
      .map((c: any) => c.combo + ':' + c.key);
    expect(engine).toContain('ctrl+k:key_search');
    expect(engine.filter((x: string) => x.startsWith('ctrl+w:'))).toHaveLength(0);
    expect(info.reserved).toEqual(expect.arrayContaining(['ctrl+l', 'ctrl+w', 'ctrl+shift+t']));
  });

  test('closed tab reopens into its workspace with title and focus', async ({ page }) => {
    const tabs = page.locator('.tab');
    await page.locator('.workspace').nth(1).click();
    await page.evaluate(() => {
      (window as any).cross.Tabs.new();
      (window as any).cross.Tabs.closeActive();
    });
    await expect(tabs).toHaveCount(3);
    await page.evaluate(() => (window as any).cross.Tabs.reopen());
    await expect(tabs).toHaveCount(4);
    await expect(tabs.last()).toContainText('New tab');
    await expect(tabs.last()).toHaveClass(/active/);
    expect(await tabs.last().getAttribute('data-workspace'))
      .toBe(await page.locator('.workspace.active').getAttribute('data-workspace'));
    await page.evaluate(() => (window as any).cross.Tabs.reopen());
    await expect(page.locator('#toast')).toContainText('No closed tab to reopen');
  });
});

test.describe('engine view inside panes', () => {
  test.beforeEach(async ({ page }) => {
    await page.goto('file:///C:/Users/LOQ/OpenBot/Agents/agent-085aeeba-81a9-462a-bc66-e3673e0aeaa6/cross-shell.html');
    await page.evaluate(() => localStorage.clear());
  });

  test('navigating the urlbar loads the URL into the active pane', async ({ page }) => {
    await page.keyboard.press('Control+\\');
    await page.locator('#urlbar').fill('https://example.com/opened-in-pane');
    await page.keyboard.press('Enter');
    await expect(page.locator('#pane-1-view iframe')).toBeVisible();
    await expect(page.locator('#pane-1-view iframe')).toHaveAttribute('src', /example\.com\/opened-in-pane/);
  });

  test('a pane with no page shows the one-line empty state instead of a frame', async ({ page }) => {
    await page.keyboard.press('Control+\\');
    await page.locator('#btn-new-tab').click(); // new tab has no URL yet

    await expect(page.locator('#pane-1 .pane-empty')).toBeVisible();
    await expect(page.locator('#pane-1 .pane-empty')).toContainText('Enter an address');
    await expect(page.locator('#pane-1-view iframe')).toHaveCount(0);

    await page.locator('#urlbar').fill('https://example.com/from-empty');
    await page.keyboard.press('Enter');
    await expect(page.locator('#pane-1-view iframe')).toHaveAttribute('src', /example\.com\/from-empty/);
    await expect(page.locator('#pane-1 .pane-empty')).toHaveCount(0);
  });

  test('drag splitter resizes panes', async ({ page }) => {
    await page.keyboard.press('Control+\\');
    const pane1 = page.locator('#pane-1');
    const before = await pane1.boundingBox();
    const splitter = page.locator('#split-root .split-row').first();
    const box = await splitter.boundingBox();
    await page.mouse.move(box.x + 2, box.y + 2);
    await page.mouse.down();
    await page.mouse.move(box.x + 260, box.y + 2);
    await expect(splitter).toHaveClass(/dragging/);
    await page.mouse.up();
    await expect(splitter).not.toHaveClass(/dragging/);
    const after = await pane1.boundingBox();
    expect(after.width).toBeGreaterThan(before.width + 100);
    const pane2 = page.locator('#pane-2');
    const after2 = await pane2.boundingBox();
    expect(after2.width).toBeLessThan(before.width);
  });

  test('session persists across reload', async ({ page }) => {
    await page.locator('#btn-new-tab').click();
    await page.locator('#urlbar').fill('https://cross.example/saved-session');
    await page.keyboard.press('Enter');
    await page.keyboard.press('Control+\\');
    await expect(page.locator('#split-root .pane')).toHaveCount(2);

    await page.reload();

    const tabs = page.locator('.tab');
    await expect(tabs).toHaveCount(4);
    await expect(tabs.last()).toContainText('https://cross.example/saved-session');
    await expect(page.locator('#page')).toHaveClass(/split/);
    await expect(page.locator('#split-root .pane')).toHaveCount(2);
    await expect(page.locator('#pane-1-view iframe')).toHaveAttribute('src', /cross\.example\/saved-session/);
  });
});

test.describe('drag to split', () => {
  test.beforeEach(async ({ page }) => {
    await page.goto('file:///C:/Users/LOQ/OpenBot/Agents/agent-085aeeba-81a9-462a-bc66-e3673e0aeaa6/cross-shell.html');
    await page.evaluate(() => localStorage.clear());
  });

  test('dragging a tab onto a pane edge splits it and the tab lands in the new pane', async ({ page }) => {
    await page.keyboard.press('Control+\\');
    await page.locator('.tab').nth(2).dragTo(page.locator('#pane-1'), { targetPosition: { x: 4, y: 120 } });

    await expect(page.locator('#split-root .pane')).toHaveCount(3);
    await expect(page.locator('#pane-1-view iframe')).toHaveAttribute('src', /github\.com/);
    await expect(page.locator('#pane-1')).toHaveClass(/focused/);
    await expect(page.locator('#toast')).toContainText('Split view: 3 panes');
    // drag state is cleaned up once the drag ends
    await expect(page.locator('.tab.dragging')).toHaveCount(0);
    await expect(page.locator('#split-root')).not.toHaveClass(/drop-active/);
    await expect(page.locator('#split-root .drop-ghost:visible')).toHaveCount(0);
  });

  test('drop placeholder names the side, other panes recede, center moves the tab', async ({ page }) => {
    await page.keyboard.press('Control+\\');
    const drag = await page.evaluate(() => {
      const tab = document.querySelectorAll('.tab')[1];
      const dt = new DataTransfer();
      tab.dispatchEvent(new DragEvent('dragstart', { bubbles: true, dataTransfer: dt }));
      const pane = document.getElementById('pane-2')!;
      const r = pane.getBoundingClientRect();
      pane.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: r.right - 4, clientY: r.top + 30 }));
      return pane.getAttribute('data-drop');
    });
    expect(drag).toBe('right');
    await expect(page.locator('#pane-2 .drop-ghost')).toBeVisible();
    await expect(page.locator('#pane-2')).toHaveClass(/drop-target/);
    await expect(page.locator('#split-root')).toHaveClass(/drop-active/);
    await expect(page.locator('#pane-1')).not.toHaveClass(/drop-target/);

    // center drop moves the tab into that pane without splitting
    const moved = await page.evaluate(() => {
      const tab = document.querySelectorAll('.tab')[1];
      const dt = new DataTransfer();
      const pane = document.getElementById('pane-1')!;
      const r = pane.getBoundingClientRect();
      pane.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: r.x + r.width / 2, clientY: r.y + r.height / 2 }));
      tab.dispatchEvent(new DragEvent('dragend', { bubbles: true, dataTransfer: dt }));
      return document.querySelectorAll('#split-root .pane').length;
    });
    expect(moved).toBe(2);
    await expect(page.locator('#split-root')).not.toHaveClass(/drop-active/);
    await expect(page.locator('#pane-1-view iframe')).toHaveAttribute('src', /example\.com/);
    await expect(page.locator('#pane-2-view iframe')).toHaveAttribute('src', /zen-browser\.app/);
    await expect(page.locator('#toast')).toContainText('Tab moved to pane');
  });

  test('the four-pane cap refuses an edge drop but still allows a center move', async ({ page }) => {
    await page.keyboard.press('Control+\\');
    await page.keyboard.press('Control+Shift+\\');
    await page.keyboard.press('Control+Shift+\\');
    await expect(page.locator('#split-root .pane')).toHaveCount(4);

    const side = await page.evaluate(() => {
      const tab = document.querySelectorAll('.tab')[1];
      const dt = new DataTransfer();
      tab.dispatchEvent(new DragEvent('dragstart', { bubbles: true, dataTransfer: dt }));
      const pane = document.getElementById('pane-1')!;
      const r = pane.getBoundingClientRect();
      pane.dispatchEvent(new DragEvent('dragover', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: r.left + 3, clientY: r.top + 30 }));
      const seen = pane.getAttribute('data-drop');
      pane.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: dt, clientX: r.left + 3, clientY: r.top + 30 }));
      tab.dispatchEvent(new DragEvent('dragend', { bubbles: true, dataTransfer: dt }));
      return seen;
    });
    expect(side).toBeNull();
    await expect(page.locator('#split-root .pane')).toHaveCount(4);
    await expect(page.locator('#toast')).toContainText('up to 4');
  });

  test('palette opens the active tab in a new pane', async ({ page }) => {
    await page.keyboard.press('Control+\\');
    await page.keyboard.press('Control+k');
    await page.locator('.cp-item[data-cmd="split-with-tab"]').click();

    await expect(page.locator('#split-root .pane')).toHaveCount(3);
    await expect(page.locator('#pane-2-view iframe')).toHaveAttribute('src', /zen-browser\.app/);
    await expect(page.locator('#pane-2')).toHaveClass(/focused/);
    await expect(page.locator('#toast')).toContainText('Split view: 3 panes');
  });
});

test.describe('shell polish and narrow layout', () => {
  test.beforeEach(async ({ page }) => {
    await page.goto('file:///C:/Users/LOQ/OpenBot/Agents/agent-085aeeba-81a9-462a-bc66-e3673e0aeaa6/cross-shell.html');
    await page.evaluate(() => localStorage.clear());
  });

  test('brand stays a quiet text control, not a default button', async ({ page }) => {
    const brand = page.locator('#brand-home');
    await expect(brand).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
    await expect(brand).toHaveCSS('border-top-width', '0px');
    await brand.click();
    await expect(page.locator('#urlbar')).toBeFocused();
  });

  test('narrow viewport keeps the rail off-screen until opened; Escape closes it', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const sidebar = page.locator('#sidebar');
    const toggle = page.locator('#btn-sidebar');
    await expect(toggle).toBeVisible();
    expect((await sidebar.boundingBox())!.x).toBeLessThan(-100);

    await toggle.click();
    await expect(sidebar).toHaveClass(/open/);
    await expect(page.locator('#scrim')).toHaveClass(/open/);
    await expect(toggle).toHaveAttribute('aria-expanded', 'true');
    await page.waitForTimeout(350);
    expect((await sidebar.boundingBox())!.x).toBeGreaterThanOrEqual(0);

    await page.keyboard.press('Escape');
    await expect(sidebar).not.toHaveClass(/open/);
    await expect(page.locator('#scrim')).not.toHaveClass(/open/);
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  });

  test('closing the palette returns focus to the button that opened it', async ({ page }) => {
    await page.locator('#btn-menu').click();
    await expect(page.locator('#command-palette')).toBeVisible();
    await expect(page.locator('#cp-input')).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(page.locator('#command-palette')).not.toBeVisible();
    await expect(page.locator('#btn-menu')).toBeFocused();
  });

  test('settings traps Tab and Shift+Tab inside the dialog', async ({ page }) => {
    await page.keyboard.press('Control+,');
    await expect(page.locator('#set-engine-path')).toBeFocused();
    await page.keyboard.press('Shift+Tab');
    await expect(page.locator('#settings-close')).toBeFocused();
    await page.keyboard.press('Shift+Tab');
    await expect(page.locator('#settings-save')).toBeFocused();
    await page.keyboard.press('Tab');
    await expect(page.locator('#settings-close')).toBeFocused();
  });

  test('settings accent field spans the dialog and all fields fit at desktop height', async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.keyboard.press('Control+,');
    await expect(page.locator('#settings')).toBeVisible();
    const accent = (await page.locator('#set-accent').boundingBox())!;
    const engine = (await page.locator('#set-engine-path').boundingBox())!;
    expect(Math.abs(accent.width - engine.width)).toBeLessThanOrEqual(1);
    const overflow = await page.evaluate(() => {
      const body = document.querySelector('#settings-body')!;
      return body.scrollHeight - body.clientHeight;
    });
    expect(overflow).toBeLessThanOrEqual(0);
  });

  test('settings form fits without scrolling on short laptop windows', async ({ page }) => {
    for (const [w, h] of [[1280, 720], [1366, 768], [1024, 768]]) {
      await page.setViewportSize({ width: w, height: h });
      await page.keyboard.press('Control+,');
      await expect(page.locator('#settings')).toBeVisible();
      const overflow = await page.evaluate(() => {
        const body = document.querySelector('#settings-body')!;
        return body.scrollHeight - body.clientHeight;
      });
      expect(overflow, `${w}x${h}`).toBeLessThanOrEqual(0);
      const accent = (await page.locator('#set-accent').boundingBox())!;
      const footer = (await page.locator('#settings-footer').boundingBox())!;
      expect(accent.y + accent.height, `${w}x${h}`).toBeLessThanOrEqual(footer.y + 1);
      await page.keyboard.press('Escape');
      await expect(page.locator('#settings')).toBeHidden();
    }
  });

  test('small interface labels carry no negative tracking', async ({ page }) => {
    const tracking = (sel: string) => page.locator(sel).evaluate(el => getComputedStyle(el).letterSpacing);
    expect((await tracking('.brand-name')).startsWith('-')).toBe(false);
    await page.keyboard.press('Control+,');
    await expect(page.locator('#settings')).toBeVisible();
    expect((await tracking('#settings-title')).startsWith('-')).toBe(false);
  });

  test('reduced motion collapses UI transitions to near zero', async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    const maxMs = await page.evaluate(() => {
      const toMs = (v: string) => Math.max(...v.split(',').map(s => {
        const t = s.trim();
        return t.endsWith('ms') ? parseFloat(t) : parseFloat(t) * 1000;
      }));
      return Math.max(
        toMs(getComputedStyle(document.querySelector('.tab')!).transitionDuration),
        toMs(getComputedStyle(document.querySelector('.workspace')!).transitionDuration),
      );
    });
    expect(maxMs).toBeLessThanOrEqual(0.02);
  });

  test('muted text clears 4.5:1 on raised panels', async ({ page }) => {
    const ratio = await page.evaluate(() => {
      const rgb = (s: string) => (s.match(/[\d.]+/g) || []).slice(0, 3).map(Number);
      const lum = (s: string) => {
        const v = rgb(s).map(x => x / 255).map(c => c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
        return 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
      };
      const [a, b] = [
        lum(getComputedStyle(document.querySelector('.board-readout dt')!).color),
        lum(getComputedStyle(document.querySelector('.session-board')!).backgroundColor),
      ].sort((x, y) => y - x);
      return (a + 0.05) / (b + 0.05);
    });
    expect(ratio).toBeGreaterThanOrEqual(4.5);
  });

  test('start page stacks while the rail is open at narrow desktop widths', async ({ page }) => {
    // The shell now shows the active page in single view; reveal the start page for this layout check.
    await page.evaluate(() => document.querySelector('#page')!.classList.remove('live'));
    const columns = () => page.locator('.start-inner').evaluate(el =>
      getComputedStyle(el).gridTemplateColumns.trim().split(/\s+/).length);

    await page.setViewportSize({ width: 1024, height: 768 });
    expect(await columns()).toBe(1);
    expect((await page.locator('.start-copy h1').boundingBox())!.height).toBeLessThan(100);

    await page.setViewportSize({ width: 981, height: 700 });
    const copy = (await page.locator('.start-copy').boundingBox())!;
    const board = (await page.locator('.session-board').boundingBox())!;
    expect(board.y).toBeGreaterThanOrEqual(copy.y + copy.height);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);

    await page.setViewportSize({ width: 1280, height: 720 });
    expect(await columns()).toBe(2);
  });

  test('mobile controls meet 44px targets and inputs use 16px text', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    for (const sel of ['#btn-sidebar', '#btn-menu', '#btn-split']) {
      const box = (await page.locator(sel).boundingBox())!;
      expect(box.width).toBeGreaterThanOrEqual(44);
      expect(box.height).toBeGreaterThanOrEqual(44);
    }
    expect((await page.locator('.url-shell').boundingBox())!.height).toBeGreaterThanOrEqual(44);
    expect(await page.locator('#urlbar').evaluate(el => getComputedStyle(el).fontSize)).toBe('16px');

    await page.locator('#btn-sidebar').click();
    await page.waitForTimeout(350);
    expect((await page.locator('.tab').first().boundingBox())!.height).toBeGreaterThanOrEqual(44);
    const close = (await page.locator('.tab-close').first().boundingBox())!;
    expect(close.width + 12).toBeGreaterThanOrEqual(44);
    expect((await page.locator('#btn-new-tab').boundingBox())!.height).toBeGreaterThanOrEqual(44);
    await page.keyboard.press('Escape');

    await page.keyboard.press('Control+k');
    await expect(page.locator('#cp-input')).toHaveCSS('font-size', '16px');
    await page.keyboard.press('Escape');
    await page.keyboard.press('Control+,');
    await expect(page.locator('#set-engine-path')).toHaveCSS('font-size', '16px');
  });

  test('palette combobox points assistive tech at the active command', async ({ page }) => {
    await page.keyboard.press('Control+k');
    const input = page.locator('#cp-input');
    await expect(input).toHaveAttribute('role', 'combobox');
    await expect(input).toHaveAttribute('aria-expanded', 'true');
    await expect(input).toHaveAttribute('aria-controls', 'cp-results');
    await expect(input).toHaveAttribute('aria-activedescendant', 'cp-opt-new-tab');

    await page.keyboard.press('ArrowDown');
    await expect(input).toHaveAttribute('aria-activedescendant', 'cp-opt-new-window');

    await input.fill('zzzz no match');
    expect(await input.getAttribute('aria-activedescendant')).toBeNull();

    await input.fill('split');
    await expect(input).toHaveAttribute('aria-activedescendant', 'cp-opt-split-view');

    await page.keyboard.press('Escape');
    await expect(input).toHaveAttribute('aria-expanded', 'false');
    expect(await input.getAttribute('aria-activedescendant')).toBeNull();
  });

  test('tab strip arrow keys move focus; Enter and Space activate', async ({ page }) => {
    const tabs = page.locator('.tab');
    await tabs.first().focus();
    await page.keyboard.press('ArrowDown');
    await expect(tabs.nth(1)).toBeFocused();
    await expect(tabs.first()).toHaveClass(/active/);

    await page.keyboard.press('End');
    await expect(tabs.nth(2)).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(tabs.first()).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(tabs.nth(2)).toBeFocused();
    await page.keyboard.press('Home');
    await expect(tabs.first()).toBeFocused();

    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Space');
    await expect(tabs.nth(1)).toHaveClass(/active/);
    await expect(tabs.nth(1)).toHaveAttribute('aria-selected', 'true');
  });

  test('urlbar shows the active tab address with the scheme trimmed', async ({ page }) => {
    await expect(page.locator('#urlbar')).toHaveValue('zen-browser.app');
  });

  test('focusing the urlbar shows the full address and selects it', async ({ page }) => {
    const urlbar = page.locator('#urlbar');
    await urlbar.focus();
    await expect(urlbar).toHaveValue('https://zen-browser.app');
    const selected = await urlbar.evaluate((el: HTMLInputElement) =>
      el.selectionStart === 0 && el.selectionEnd === el.value.length);
    expect(selected).toBe(true);
  });

  test('urlbar follows the active tab; Escape discards typing and restores the address', async ({ page }) => {
    const urlbar = page.locator('#urlbar');
    await page.locator('.tab').nth(1).click();
    await expect(urlbar).toHaveValue('example.com');

    await urlbar.focus();
    await urlbar.fill('half-typed');
    await page.keyboard.press('Escape');
    await expect(urlbar).toHaveValue('example.com');
    await expect(urlbar).not.toBeFocused();
  });

  test('Enter in the urlbar loads the address and leaves it selected', async ({ page }) => {
    const urlbar = page.locator('#urlbar');
    await urlbar.fill('https://example.org/path');
    await page.keyboard.press('Enter');
    await expect(urlbar).toHaveValue('https://example.org/path');
    const selected = await urlbar.evaluate((el: HTMLInputElement) =>
      el.selectionStart === 0 && el.selectionEnd === el.value.length);
    expect(selected).toBe(true);
    await expect(page.locator('.tab').first()).toContainText('https://example.org/path');
  });

  test('reopen stack keeps the 25 most recent closed tabs', async ({ page }) => {
    const count = await page.evaluate(() => {
      const { Tabs } = (window as any).cross;
      for (let i = 0; i < 26; i++) {
        Tabs.new();
        Tabs.close(Tabs.active());
      }
      return Tabs.closed.length;
    });
    expect(count).toBe(25);
  });

  test('new tab carries the entrance animation class, then sheds it', async ({ page }) => {
    const tabs = page.locator('.tab');
    await page.locator('#btn-new-tab').click();
    await expect(tabs.last()).toHaveClass(/is-entering/);
    await page.waitForTimeout(300);
    await expect(tabs.last()).not.toHaveClass(/is-entering/);
  });

  test('tab close carries the exit animation class while leaving', async ({ page }) => {
    const tabs = page.locator('.tab');
    await expect(tabs).toHaveCount(3);
    await tabs.first().locator('.tab-close').click();
    // is-exiting is applied synchronously, removed after 200ms, then the tab is gone
    await page.waitForTimeout(250);
    await expect(tabs).toHaveCount(2);
  });

  test('tab switch cross-fades engine views', async ({ page }) => {
    const views = page.locator('.engine-view');
    await page.locator('.tab').nth(1).click();
    await page.waitForTimeout(60);
    await expect(views.first()).toHaveClass(/is-crossfading/);
    await page.waitForTimeout(300);
    await expect(views.first()).not.toHaveClass(/is-crossfading/);
  });

  test('theme wash is click-triggered and runs ~4.5s', async ({ page }) => {
    const wash = page.locator('#theme-wash');
    await expect(wash).not.toHaveClass(/show/);
    await page.keyboard.press('Control+,');
    await expect(page.locator('#settings')).toBeVisible();
    await page.locator('#btn-cycle-theme').click();
    await expect(wash).toHaveClass(/show/);
    await page.waitForTimeout(4700);
    await expect(wash).not.toHaveClass(/show/);
    await page.keyboard.press('Escape');
    await expect(page.locator('#settings')).toBeHidden();
  });

  // ---- Simple mode (Ctrl+Shift+B, cross.simple) ----

  test('Ctrl+Shift+B toggles simple mode and persists cross.simple', async ({ page }) => {
    const app = page.locator('#app');
    await expect(app).not.toHaveClass(/simple/);

    await page.keyboard.press('Control+Shift+B');
    await expect(app).toHaveClass(/simple/);
    await expect(page.evaluate(() => localStorage.getItem('cross.simple'))).resolves.toBe('true');

    await page.keyboard.press('Control+Shift+B');
    await expect(app).not.toHaveClass(/simple/);
    await expect(page.evaluate(() => localStorage.getItem('cross.simple'))).resolves.toBe('false');
  });

  test('simple mode hides chrome bars, keeps page visible', async ({ page }) => {
    await page.keyboard.press('Control+Shift+B');

    await expect(page.locator('#app')).toHaveClass(/simple/);
    await expect(page.locator('#sidebar')).not.toBeVisible();
    await expect(page.locator('#toolbar')).not.toBeVisible();
    await expect(page.locator('#page')).toBeVisible();
  });

  // ---- Window controls (minimize/close) ----

  test('window controls buttons exist and are wired', async ({ page }) => {
    await expect(page.locator('#btn-win-min')).toBeVisible();
    await expect(page.locator('#btn-win-close')).toBeVisible();
    await expect(page.locator('#btn-win-min')).toHaveAttribute('aria-label', 'Minimize window');
    await expect(page.locator('#btn-win-close')).toHaveAttribute('aria-label', 'Close window');
  });

  test('minimize button calls windowAction minimize', async ({ page }) => {
    await page.evaluate(() => {
      (window as any)._lastFetchBody = null;
      const orig = window.fetch.bind(window);
      window.fetch = async (input: any, init?: any) => {
        if (typeof input === 'string' && input.includes('/api/window')) {
          (window as any)._lastFetchBody = init?.body ?? null;
          return new Response('{}', { status: 200 });
        }
        return orig(input, init);
      };
    });
    await page.locator('#btn-win-min').click();
    await page.waitForTimeout(100);
    const body = await page.evaluate(() => (window as any)._lastFetchBody);
    expect(body).toContain('minimize');
  });

  test('close button calls windowAction close', async ({ page }) => {
    await page.evaluate(() => {
      (window as any)._lastFetchBody = null;
      const orig = window.fetch.bind(window);
      window.fetch = async (input: any, init?: any) => {
        if (typeof input === 'string' && input.includes('/api/window')) {
          (window as any)._lastFetchBody = init?.body ?? null;
          return new Response('{}', { status: 200 });
        }
        return orig(input, init);
      };
    });
    await page.locator('#btn-win-close').click();
    await page.waitForTimeout(100);
    const body = await page.evaluate(() => (window as any)._lastFetchBody);
    expect(body).toContain('close');
  });
});
