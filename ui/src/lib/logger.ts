import type { App } from 'vue'
import { getBasePath } from '@/lib/api'

export interface ClientLogPayload {
  level: 'info' | 'warn' | 'error'
  source: string
  message: string
  route?: string
  stack?: string
  request_id?: string
  status?: number
}

let reportingInFlight = false

/**
 * Ships a sanitized client-side error/warning to `POST /api/v1/logs/client`
 * so both user-visible UI errors and server logs land in `<CONFIG_DIR>/logs/marquee.log`.
 */
export function reportClientLog(payload: ClientLogPayload): void {
  if (reportingInFlight) return
  reportingInFlight = true

  const body = JSON.stringify({
    level: payload.level,
    source: payload.source,
    message: payload.message,
    route: payload.route ?? (typeof window !== 'undefined' ? window.location.pathname : undefined),
    stack: payload.stack,
    request_id: payload.request_id,
    status: payload.status,
  })

  const url = `${getBasePath()}/api/v1/logs/client`

  fetch(url, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      'X-Requested-With': 'Marquee',
    },
    credentials: 'same-origin',
    keepalive: true,
    body,
  })
    .catch(() => {
      // Never recurse or throw if the backend is temporarily unreachable.
    })
    .finally(() => {
      reportingInFlight = false
    })
}

export function installGlobalErrorLogging(app: App): void {
  app.config.errorHandler = (err, _instance, info) => {
    const message = err instanceof Error ? err.message : String(err)
    const stack = err instanceof Error ? err.stack : undefined
    reportClientLog({
      level: 'error',
      source: `vue.errorHandler:${info}`,
      message,
      stack,
    })
  }

  if (typeof window !== 'undefined') {
    window.addEventListener('error', (event) => {
      reportClientLog({
        level: 'error',
        source: 'window.error',
        message: event.message || 'Uncaught window error',
        stack: event.error instanceof Error ? event.error.stack : undefined,
      })
    })

    window.addEventListener('unhandledrejection', (event) => {
      const reason = event.reason
      const message = reason instanceof Error ? reason.message : String(reason)
      const stack = reason instanceof Error ? reason.stack : undefined
      reportClientLog({
        level: 'error',
        source: 'window.unhandledrejection',
        message,
        stack,
      })
    })
  }
}
