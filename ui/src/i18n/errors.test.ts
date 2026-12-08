import { describe, expect, it } from 'vitest'
import { ApiError } from '@/lib/api'
import { formatApiError } from './errors'

describe('formatApiError', () => {
  it('translates generic transport/server error codes and preserves requestId', () => {
    const err = new ApiError(0, 'network_error', 'raw msg')
    expect(formatApiError(err)).toBe('Unable to reach the Marquee server.')

    const internal = new ApiError(500, 'internal_error', 'boom', 'req-123')
    expect(formatApiError(internal)).toBe('An internal server error occurred. (Ref: req-123)')
  })

  it('preserves specific domain error messages from the backend', () => {
    const badReq = new ApiError(400, 'bad_request', 'Invalid password length', 'req-9')
    expect(formatApiError(badReq)).toBe('Invalid password length (Ref: req-9)')
  })

  it('falls back cleanly for unknown non-ApiError values', () => {
    expect(formatApiError(null)).toBe('An unexpected error occurred.')
    expect(formatApiError(new Error('Something broke'))).toBe('Something broke')
  })
})
