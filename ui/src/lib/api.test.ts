import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ApiError, apiFetch, getBasePath } from './api'

describe('apiFetch & error correlation', () => {
  const fetchMock = vi.fn()

  beforeEach(() => {
    vi.stubGlobal('fetch', fetchMock)
    window.__MARQUEE_BASE__ = ''
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    fetchMock.mockReset()
  })

  it('prefixes subpath base and attaches X-Requested-With: Marquee', async () => {
    window.__MARQUEE_BASE__ = '/marquee/'
    expect(getBasePath()).toBe('/marquee')

    fetchMock.mockResolvedValueOnce(
      new Response(JSON.stringify({ status: 'ok' }), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
    )

    const res = await apiFetch<{ status: string }>('/api/v1/health')
    expect(res.status).toBe('ok')
    expect(fetchMock).toHaveBeenCalledTimes(1)

    const [url, init] = fetchMock.mock.calls[0]
    expect(url).toBe('/marquee/api/v1/health')
    const headers = init.headers as Headers
    expect(headers.get('X-Requested-With')).toBe('Marquee')
  })

  it('captures x-request-id on errors and reports to /api/v1/logs/client', async () => {
    fetchMock
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ error: 'Invalid credentials', code: 'unauthorized' }), {
          status: 401,
          headers: {
            'content-type': 'application/json',
            'x-request-id': 'req-998877',
          },
        }),
      )
      .mockResolvedValueOnce(new Response(null, { status: 204 }))

    await expect(
      apiFetch('/api/v1/auth/login', {
        method: 'POST',
        body: JSON.stringify({ username: 'admin', password: 'wrong' }),
      }),
    ).rejects.toMatchObject({
      status: 401,
      code: 'unauthorized',
      requestId: 'req-998877',
    })

    // Second call should be the client error report with correlated request_id
    expect(fetchMock).toHaveBeenCalledTimes(2)
    const [logUrl, logInit] = fetchMock.mock.calls[1]
    expect(logUrl).toBe('/api/v1/logs/client')
    const body = JSON.parse(logInit.body as string)
    expect(body.request_id).toBe('req-998877')
    expect(body.status).toBe(401)

    const err = new ApiError(500, 'internal_error', 'Boom', 'abc123')
    expect(err.displayMessage()).toBe('Boom (Ref: abc123)')
  })
})
