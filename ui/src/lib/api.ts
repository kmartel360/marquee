import { reportClientLog } from '@/lib/logger'

declare global {
  interface Window {
    __MARQUEE_BASE__?: string
  }
}

export function getBasePath(): string {
  const fromWindow = window.__MARQUEE_BASE__
  if (typeof fromWindow === 'string') {
    return fromWindow.replace(/\/+$/, '')
  }
  const fromMeta =
    typeof document !== 'undefined'
      ? document.querySelector('meta[name="marquee-base"]')?.getAttribute('content')
      : null
  const raw = fromMeta ?? ''
  return raw.replace(/\/+$/, '')
}

export class ApiError extends Error {
  status: number
  code: string
  requestId: string | null

  constructor(status: number, code: string, message: string, requestId: string | null = null) {
    super(message)
    this.status = status
    this.code = code
    this.requestId = requestId
  }

  /** Clean user-facing string with optional correlation reference for logs. */
  displayMessage(): string {
    return this.requestId ? `${this.message} (Ref: ${this.requestId})` : this.message
  }
}

export async function apiFetch<T>(path: string, init: RequestInit = {}): Promise<T> {
  const normalizedPath = path.startsWith('/') ? path : `/${path}`
  const url = `${getBasePath()}${normalizedPath}`
  const headers = new Headers(init.headers)
  headers.set('Accept', 'application/json')
  headers.set('X-Requested-With', 'Marquee')
  if (init.body && !headers.has('Content-Type')) {
    headers.set('Content-Type', 'application/json')
  }

  let res: Response
  try {
    res = await fetch(url, {
      ...init,
      headers,
      credentials: 'same-origin',
    })
  } catch (err) {
    if ((err instanceof DOMException && err.name === 'AbortError') || init.signal?.aborted) {
      throw err
    }
    const message = err instanceof Error ? err.message : 'Network error'
    if (normalizedPath !== '/api/v1/logs/client') {
      reportClientLog({
        level: 'error',
        source: `api.network:${normalizedPath}`,
        message,
      })
    }
    throw new ApiError(0, 'network_error', 'Unable to reach the Marquee server')
  }

  if (res.status === 204) {
    return undefined as T
  }

  const requestId = res.headers.get('x-request-id')
  const contentType = res.headers.get('content-type') ?? ''
  const isJson = contentType.includes('application/json')
  const payload = isJson ? await res.json() : null

  if (!res.ok) {
    const message = payload?.error ?? `Request failed with status ${res.status}`
    const code = payload?.code ?? 'http_error'

    // Report unexpected API failures (skip normal 401 session checks on /auth/me).
    const isExpectedAuthCheck = normalizedPath === '/api/v1/auth/me' && res.status === 401
    if (!isExpectedAuthCheck && normalizedPath !== '/api/v1/logs/client') {
      reportClientLog({
        level: res.status >= 500 ? 'error' : 'warn',
        source: `api.http:${normalizedPath}`,
        message: `${code}: ${message}`,
        request_id: requestId ?? undefined,
        status: res.status,
      })
    }

    throw new ApiError(res.status, code, message, requestId)
  }

  return payload as T
}
