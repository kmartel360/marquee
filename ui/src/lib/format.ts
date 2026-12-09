import { i18n } from '@/i18n'

function activeLocale(override?: string): string {
  return override || i18n.global.locale.value || 'en'
}

function toDate(value: Date | string | number): Date | null {
  const d = value instanceof Date ? value : new Date(value)
  return Number.isNaN(d.getTime()) ? null : d
}

/**
 * Format a date using the active UI locale via `Intl.DateTimeFormat`.
 */
export function formatDate(
  value: Date | string | number,
  options: Intl.DateTimeFormatOptions = { year: 'numeric', month: 'short', day: 'numeric' },
  locale?: string,
): string {
  const d = toDate(value)
  if (!d) return ''
  return new Intl.DateTimeFormat(activeLocale(locale), options).format(d)
}

/**
 * Format a date + time using the active UI locale via `Intl.DateTimeFormat`.
 */
export function formatDateTime(
  value: Date | string | number,
  options: Intl.DateTimeFormatOptions = {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    hour: 'numeric',
    minute: '2-digit',
  },
  locale?: string,
): string {
  const d = toDate(value)
  if (!d) return ''
  return new Intl.DateTimeFormat(activeLocale(locale), options).format(d)
}

/**
 * Format a number using the active UI locale via `Intl.NumberFormat`.
 */
export function formatNumber(
  value: number,
  options?: Intl.NumberFormatOptions,
  locale?: string,
): string {
  return new Intl.NumberFormat(activeLocale(locale), options).format(value)
}

const RELATIVE_DIVISIONS: readonly { amount: number; unit: Intl.RelativeTimeFormatUnit }[] = [
  { amount: 60, unit: 'second' },
  { amount: 60, unit: 'minute' },
  { amount: 24, unit: 'hour' },
  { amount: 7, unit: 'day' },
  { amount: 4.34524, unit: 'week' },
  { amount: 12, unit: 'month' },
  { amount: Number.POSITIVE_INFINITY, unit: 'year' },
]

/**
 * Format a relative time offset (e.g. "2 hours ago", "in 3 days") using `Intl.RelativeTimeFormat`.
 */
export function formatRelativeTime(
  value: Date | string | number,
  now: Date | number = Date.now(),
  locale?: string,
): string {
  const target = toDate(value)
  if (!target) return ''
  const nowMs = now instanceof Date ? now.getTime() : now
  let duration = (target.getTime() - nowMs) / 1000

  const rtf = new Intl.RelativeTimeFormat(activeLocale(locale), { numeric: 'auto' })
  for (const division of RELATIVE_DIVISIONS) {
    if (Math.abs(duration) < division.amount) {
      return rtf.format(Math.round(duration), division.unit)
    }
    duration /= division.amount
  }
  return ''
}

const TMDB_POSTER_W500_PREFIX = 'https://image.tmdb.org/t/p/w500/'

/**
 * Downsize TMDB `w500` poster URLs for dense grids and thumbnails to reduce
 * image decode and bandwidth overhead while leaving non-TMDB URLs untouched.
 */
export function posterThumbUrl(
  url: string | null | undefined,
  size: 'w342' | 'w185' = 'w342',
): string | undefined {
  if (!url) return undefined
  if (url.startsWith(TMDB_POSTER_W500_PREFIX)) {
    return `https://image.tmdb.org/t/p/${size}/${url.slice(TMDB_POSTER_W500_PREFIX.length)}`
  }
  return url
}
