#!/usr/bin/env node
/**
 * Validates all locale JSON files under `ui/src/i18n/locales/` against `en.json`:
 * - Valid JSON object syntax
 * - Non-empty string leaf values
 * - No extra/unknown keys compared to `en.json`
 * - Matching `{placeholder}` interpolation tokens for every translated key
 * - Reports missing keys (fails CI by default; pass `--allow-partial` to warn only)
 */
import { readdirSync, readFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = fileURLToPath(new URL('.', import.meta.url))
const localesDir = resolve(__dirname, '../src/i18n/locales')
const allowPartial = process.argv.includes('--allow-partial')

function flatten(obj, prefix = '', out = new Map()) {
  if (obj === null || typeof obj !== 'object' || Array.isArray(obj)) {
    throw new Error(`Expected object at "${prefix || '<root>'}"`)
  }
  for (const [key, value] of Object.entries(obj)) {
    const path = prefix ? `${prefix}.${key}` : key
    if (typeof value === 'string') {
      out.set(path, value)
    } else if (value !== null && typeof value === 'object' && !Array.isArray(value)) {
      flatten(value, path, out)
    } else {
      throw new Error(`Invalid value at "${path}": expected string or nested object`)
    }
  }
  return out
}

function extractPlaceholders(str) {
  const matches = new Set()
  for (const m of str.matchAll(/\{([a-zA-Z0-9_]+)\}/g)) {
    matches.add(m[1])
  }
  return [...matches].sort()
}

function readLocale(filePath) {
  const raw = readFileSync(filePath, 'utf8')
  const parsed = JSON.parse(raw)
  return flatten(parsed)
}

const files = readdirSync(localesDir)
  .filter((f) => f.endsWith('.json'))
  .sort()

if (!files.includes('en.json')) {
  console.error('ERROR: Canonical locale file en.json not found in', localesDir)
  process.exit(1)
}

let hasError = false
const baseMap = readLocale(join(localesDir, 'en.json'))

for (const [key, val] of baseMap) {
  if (val.trim().length === 0) {
    console.error(`ERROR [en.json]: empty translation value for "${key}"`)
    hasError = true
  }
}

for (const file of files) {
  if (file === 'en.json') continue
  let targetMap
  try {
    targetMap = readLocale(join(localesDir, file))
  } catch (err) {
    console.error(`ERROR [${file}]: ${err.message}`)
    hasError = true
    continue
  }

  for (const [key, val] of targetMap) {
    if (!baseMap.has(key)) {
      console.error(`ERROR [${file}]: unknown key "${key}" not present in en.json`)
      hasError = true
      continue
    }
    if (val.trim().length === 0) {
      console.error(`ERROR [${file}]: empty translation value for "${key}"`)
      hasError = true
      continue
    }
    const baseVars = extractPlaceholders(baseMap.get(key))
    const targetVars = extractPlaceholders(val)
    if (baseVars.join(',') !== targetVars.join(',')) {
      console.error(
        `ERROR [${file}]: placeholder mismatch for "${key}" (expected {${baseVars.join(', ')}}, got {${targetVars.join(', ')}})`,
      )
      hasError = true
    }
  }

  for (const key of baseMap.keys()) {
    if (!targetMap.has(key)) {
      const msg = `[${file}]: missing key "${key}"`
      if (allowPartial) {
        console.warn(`WARN ${msg}`)
      } else {
        console.error(`ERROR ${msg}`)
        hasError = true
      }
    }
  }
}

if (hasError) {
  process.exit(1)
}

console.log(`i18n check passed: ${files.length} locale file(s), ${baseMap.size} canonical key(s).`)
