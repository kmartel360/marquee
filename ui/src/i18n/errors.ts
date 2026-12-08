import { i18n } from '@/i18n'
import { ApiError } from '@/lib/api'

/**
 * Translate an `ApiError` or unknown thrown error for UI display.
 *
 * - For generic transport/server codes (`network_error`, `internal_error`, `not_found`,
 *   `rate_limited`, `service_unavailable`), prefers the localized `errors.<code>` string
 *   when no more specific server message is desired, or uses `err.message` when the server
 *   returned a specific domain message (e.g. `bad_request`, `conflict`, `unauthorized`).
 * - Always preserves `(Ref: <requestId>)` when present.
 */
const GENERIC_CODE_TRANSLATIONS = new Set([
  'network_error',
  'internal_error',
  'not_found',
  'rate_limited',
  'service_unavailable',
])

export function formatApiError(err: unknown, fallbackKey: string = 'errors.unknown'): string {
  if (err instanceof ApiError) {
    const codeKey = `errors.${err.code}`
    const hasTranslation = i18n.global.te(codeKey)
    const base =
      hasTranslation && (GENERIC_CODE_TRANSLATIONS.has(err.code) || !err.message.trim())
        ? i18n.global.t(codeKey)
        : err.message || (hasTranslation ? i18n.global.t(codeKey) : i18n.global.t(fallbackKey))
    return err.requestId ? `${base} (${i18n.global.t('errors.refLabel', { id: err.requestId })})` : base
  }
  if (err instanceof Error && err.message.trim()) {
    return err.message
  }
  return i18n.global.t(fallbackKey)
}
