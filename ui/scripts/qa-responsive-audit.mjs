#!/usr/bin/env node
/**
 * Zero-dependency headless Chrome CDP Responsive & Smoke Audit for Marquee.
 *
 * Usage:
 *   MARQUEE_URL=http://127.0.0.1:19898 node ui/scripts/qa-responsive-audit.mjs
 *
 * Checks every top-level view and all 14 settings panels across:
 *   - 390x844  (Phone)
 *   - 768x1024 (Tablet)
 *   - 1440x900 (Desktop)
 *
 * Asserts:
 *   1. Zero horizontal overflow (scrollWidth <= innerWidth)
 *   2. Zero uncaught JS exceptions or console.error calls
 *   3. Zero >= 400 API responses
 *   4. Zero visible form inputs/selects/textareas with computed font-size < 16px on 390px mobile
 */

import { spawn } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const BASE_URL = (process.env.MARQUEE_URL || 'http://127.0.0.1:19898').replace(/\/+$/, '')
const CHROME_BIN = process.env.CHROME_PATH || 'google-chrome'
const CDP_PORT = Number(process.env.CDP_PORT || 19222)

const VIEWPORTS = [
  { name: 'phone', width: 390, height: 844, mobile: true },
  { name: 'tablet', width: 768, height: 1024, mobile: true },
  { name: 'desktop', width: 1440, height: 900, mobile: false },
]

const ROUTES = [
  '/',
  '/queue',
  '/calendar',
  '/wanted',
  '/collections',
  '/search',
  '/account/profile',
  '/account/appearance',
  '/settings/general',
  '/settings/libraries',
  '/settings/media-management',
  '/settings/media-servers',
  '/settings/integrations',
  '/settings/metadata',
  '/settings/notifications',
  '/settings/quality',
  '/settings/indexers',
  '/settings/downloads',
  '/settings/auth',
  '/settings/iam',
  '/settings/security',
  '/settings/system',
]

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms))
}

async function ensureAuthCookie() {
  const statusRes = await fetch(`${BASE_URL}/api/v1/auth/status`)
  if (!statusRes.ok) {
    throw new Error(`Marquee server not ready at ${BASE_URL} (status ${statusRes.status})`)
  }
  const status = await statusRes.json()
  let setCookie = null

  if (status.setup_required) {
    const setupRes = await fetch(`${BASE_URL}/api/v1/auth/setup`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        'X-Requested-With': 'Marquee',
      },
      body: JSON.stringify({ username: 'qa_admin', password: 'qa_super_secure_password' }),
    })
    if (!setupRes.ok) {
      throw new Error(`First-run setup failed: ${setupRes.status} ${await setupRes.text()}`)
    }
    setCookie = setupRes.headers.get('set-cookie')
    const cookiePair = setCookie?.split(';')[0] ?? ''
    // Complete onboarding so navigation guards allow visiting all views
    await fetch(`${BASE_URL}/api/v1/auth/onboarding`, {
      method: 'PATCH',
      headers: {
        'Content-Type': 'application/json',
        'X-Requested-With': 'Marquee',
        Cookie: cookiePair,
      },
      body: JSON.stringify({ completed: true }),
    })
  } else {
    const loginRes = await fetch(`${BASE_URL}/api/v1/auth/login`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        'X-Requested-With': 'Marquee',
      },
      body: JSON.stringify({
        username: process.env.QA_USER || 'qa_admin',
        password: process.env.QA_PASSWORD || 'qa_super_secure_password',
      }),
    })
    if (!loginRes.ok) {
      throw new Error(`Login failed: ${loginRes.status} ${await loginRes.text()}`)
    }
    setCookie = loginRes.headers.get('set-cookie')
  }

  const pair = (setCookie || '').split(';')[0]
  const eqIdx = pair.indexOf('=')
  if (eqIdx <= 0) {
    throw new Error(`No session cookie returned from ${BASE_URL}`)
  }
  return { name: pair.slice(0, eqIdx), value: pair.slice(eqIdx + 1) }
}

class CdpClient {
  constructor(ws) {
    this.ws = ws
    this.nextId = 1
    this.pending = new Map()
    this.listeners = new Map()
    ws.addEventListener('message', (ev) => {
      const msg = JSON.parse(String(ev.data))
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id)
        this.pending.delete(msg.id)
        if (msg.error) reject(new Error(msg.error.message || JSON.stringify(msg.error)))
        else resolve(msg.result)
      } else if (msg.method) {
        const list = this.listeners.get(msg.method) || []
        for (const fn of list) fn(msg.params)
      }
    })
  }

  on(method, fn) {
    if (!this.listeners.has(method)) this.listeners.set(method, [])
    this.listeners.get(method).push(fn)
  }

  send(method, params = {}, timeoutMs = 10000) {
    const id = this.nextId++
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        if (this.pending.has(id)) {
          this.pending.delete(id)
          reject(new Error(`CDP timeout after ${timeoutMs}ms on ${method}`))
        }
      }, timeoutMs)
      this.pending.set(id, {
        resolve: (val) => {
          clearTimeout(timer)
          resolve(val)
        },
        reject: (err) => {
          clearTimeout(timer)
          reject(err)
        },
      })
      this.ws.send(JSON.stringify({ id, method, params }))
    })
  }
}

async function launchChrome() {
  const userDataDir = mkdtempSync(join(tmpdir(), 'marquee-qa-chrome-'))
  const proc = spawn(
    CHROME_BIN,
    [
      '--headless=new',
      '--no-sandbox',
      '--disable-gpu',
      '--disable-dev-shm-usage',
      `--remote-debugging-port=${CDP_PORT}`,
      `--user-data-dir=${userDataDir}`,
      'about:blank',
    ],
    { stdio: 'ignore' },
  )

  let wsUrl = null
  for (let i = 0; i < 40; i++) {
    try {
      const res = await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`)
      if (res.ok) {
        const targets = await res.json()
        const page = targets.find((t) => t.type === 'page' && t.webSocketDebuggerUrl)
        if (page) {
          wsUrl = page.webSocketDebuggerUrl
          break
        }
      }
    } catch {
      // Wait for Chrome to bind CDP port
    }
    await sleep(150)
  }

  if (!wsUrl) {
    proc.kill('SIGKILL')
    rmSync(userDataDir, { recursive: true, force: true })
    throw new Error(`Timed out waiting for Chrome CDP on port ${CDP_PORT}`)
  }

  const ws = new WebSocket(wsUrl)
  await new Promise((resolve, reject) => {
    ws.addEventListener('open', resolve, { once: true })
    ws.addEventListener('error', reject, { once: true })
  })

  return {
    cdp: new CdpClient(ws),
    close: () => {
      try {
        ws.close()
      } catch {}
      try {
        proc.kill('SIGKILL')
      } catch {}
      try {
        rmSync(userDataDir, { recursive: true, force: true })
      } catch {}
    },
  }
}

async function main() {
  const cookie = await ensureAuthCookie()
  const { cdp, close } = await launchChrome()

  const failures = []
  let activeRoute = ''
  let activeViewport = ''

  try {
    await cdp.send('Page.enable')
    await cdp.send('Runtime.enable')
    await cdp.send('Network.enable')

    cdp.on('Runtime.exceptionThrown', (p) => {
      const text = p.exceptionDetails?.exception?.description || p.exceptionDetails?.text || 'JS exception'
      failures.push(`[${activeViewport}] ${activeRoute} — Uncaught JS error: ${text}`)
    })

    cdp.on('Runtime.consoleAPICalled', (p) => {
      if (p.type === 'error') {
        const text = (p.args || []).map((a) => a.value ?? a.description ?? '').join(' ')
        failures.push(`[${activeViewport}] ${activeRoute} — console.error: ${text}`)
      }
    })

    cdp.on('Network.responseReceived', (p) => {
      const url = p.response?.url || ''
      const status = p.response?.status || 0
      if (url.startsWith(`${BASE_URL}/api/`) && !url.includes('/api/v1/events') && status >= 400) {
        failures.push(`[${activeViewport}] ${activeRoute} — HTTP ${status} on ${url}`)
      }
    })

    const parsed = new URL(BASE_URL)
    await cdp.send('Network.setCookie', {
      name: cookie.name,
      value: cookie.value,
      domain: parsed.hostname,
      path: '/',
      httpOnly: true,
    })

    // Load SPA once so EventSource (/api/v1/events) stays cleanly reused across client-side navigations
    await cdp.send('Page.navigate', { url: `${BASE_URL}/` })
    await sleep(900)

    let totalChecks = 0
    for (const vp of VIEWPORTS) {
      activeViewport = vp.name
      console.log(`Auditing viewport: ${vp.name} (${vp.width}x${vp.height})...`)
      await cdp.send('Emulation.setDeviceMetricsOverride', {
        width: vp.width,
        height: vp.height,
        deviceScaleFactor: vp.mobile ? 2 : 1,
        mobile: vp.mobile,
      })
      await sleep(150)

      for (const route of ROUTES) {
        activeRoute = route
        totalChecks++
        try {
          await cdp.send('Runtime.evaluate', {
            expression: `(() => {
              if (location.pathname !== ${JSON.stringify(route)}) {
                history.pushState({}, '', ${JSON.stringify(route)});
                window.dispatchEvent(new PopStateEvent('popstate'));
              }
            })()`,
          })
          await sleep(250)

          const evalRes = await cdp.send('Runtime.evaluate', {
            returnByValue: true,
            expression: `(() => {
              const docW = document.documentElement.scrollWidth;
              const winW = window.innerWidth;
              const overflowPx = Math.max(0, docW - winW);
              const smallInputs = [];
              if (winW <= 480) {
                const fields = document.querySelectorAll('input:not([type="checkbox"]):not([type="radio"]):not([type="hidden"]):not([type="range"]):not([type="file"]), select, textarea');
                for (const el of fields) {
                  const rect = el.getBoundingClientRect();
                  if (rect.width === 0 || rect.height === 0) continue;
                  const fs = parseFloat(getComputedStyle(el).fontSize || '16');
                  if (fs < 15.9) {
                    smallInputs.push({ tag: el.tagName.toLowerCase(), id: el.id || '', fontSize: fs });
                  }
                }
              }
              return { overflowPx, docW, winW, smallInputs, path: location.pathname };
            })()`,
          })

          const data = evalRes?.result?.value
          if (!data) {
            failures.push(`[${vp.name}] ${route} — Failed to evaluate DOM metrics`)
            continue
          }
          if (data.overflowPx > 1) {
            failures.push(
              `[${vp.name}] ${route} — Horizontal overflow: scrollWidth=${data.docW}px > innerWidth=${data.winW}px (+${data.overflowPx}px)`,
            )
          }
          if (data.smallInputs && data.smallInputs.length > 0) {
            failures.push(
              `[${vp.name}] ${route} — iOS auto-zoom risk (<16px font): ${JSON.stringify(data.smallInputs.slice(0, 3))}`,
            )
          }
        } catch (err) {
          failures.push(`[${vp.name}] ${route} — Audit error: ${err instanceof Error ? err.message : String(err)}`)
        }
      }
    }

    console.log(
      `Responsive & Smoke Audit completed: ${totalChecks} route×viewport checks (${ROUTES.length} routes × ${VIEWPORTS.length} viewports).`,
    )
    if (failures.length > 0) {
      console.error(`\nFound ${failures.length} issue(s):`)
      for (const f of failures) console.error(`  - ${f}`)
      close()
      process.exit(1)
    } else {
      console.log('ALL CHECKS PASSED: 0 horizontal overflows, 0 console/JS errors, 0 failed API calls, 0 iOS auto-zoom inputs.')
      close()
      process.exit(0)
    }
  } finally {
    close()
  }
}

main().catch((err) => {
  console.error(err)
  process.exit(1)
})
