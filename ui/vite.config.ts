import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { fileURLToPath, URL } from 'node:url'
import tailwindcss from '@tailwindcss/vite'
import vue from '@vitejs/plugin-vue'
import { defineConfig, type Plugin } from 'vite'

/**
 * Rewrites named barrel imports from `lucide-vue-next` into direct per-icon
 * imports so Rollup does not traverse 1,600+ unused icon modules during builds.
 */
function lucideDirectImports(): Plugin {
  const toKebab = (name: string) =>
    name
      .replace(/([a-z0-9])([A-Z])/g, '$1-$2')
      .replace(/([A-Z])([A-Z][a-z])/g, '$1-$2')
      .replace(/([a-z])([0-9])/g, '$1-$2')
      .toLowerCase()

  return {
    name: 'lucide-direct-imports',
    enforce: 'pre',
    transform(code, id) {
      if (id.includes('node_modules') || !code.includes('lucide-vue-next')) return null
      return code.replace(
        /import\s*\{([^}]+)\}\s*from\s*['"]lucide-vue-next['"][ \t]*;?/g,
        (_match, specifiers: string) =>
          specifiers
            .split(',')
            .map((s) => s.trim())
            .filter(Boolean)
            .map((spec) => {
              const [orig, alias] = spec.split(/\s+as\s+/).map((p) => p.trim())
              const local = alias || orig
              return `import ${local} from 'lucide-vue-next/dist/esm/icons/${toKebab(orig)}.js';`
            })
            .join('\n'),
      )
    },
  }
}

/**
 * Rewrites named barrel imports from `reka-ui` into direct module imports using
 * `reka-ui/dist/index.js`'s export map so Rollup avoids traversing ~4,000 files.
 */
function rekaDirectImports(): Plugin {
  const rekaDist = fileURLToPath(new URL('./node_modules/reka-ui/dist', import.meta.url))
  const exportMap = new Map<string, { file: string; imported: string }>()

  const loadMap = () => {
    if (exportMap.size > 0) return
    const src = readFileSync(resolve(rekaDist, 'index.js'), 'utf8')
    const localToSource = new Map<string, { file: string; imported: string }>()

    for (const m of src.matchAll(/import\s*\{([^}]+)\}\s*from\s*["']([^"']+)["'];?/g)) {
      const targetFile = resolve(rekaDist, m[2]).replace(/\\/g, '/')
      for (const part of m[1].split(',')) {
        const trimmed = part.trim()
        if (!trimmed) continue
        const [orig, alias] = trimmed.split(/\s+as\s+/).map((p) => p.trim())
        localToSource.set(alias || orig, { file: targetFile, imported: orig })
      }
    }

    const expMatch = src.match(/export\s*\{([^}]+)\}/)
    if (expMatch) {
      for (const part of expMatch[1].split(',')) {
        const trimmed = part.trim()
        if (!trimmed) continue
        const [local, exported] = trimmed.split(/\s+as\s+/).map((p) => p.trim())
        const entry = localToSource.get(local)
        if (entry) {
          exportMap.set(exported || local, entry)
        }
      }
    }
  }

  return {
    name: 'reka-direct-imports',
    enforce: 'pre',
    transform(code, id) {
      if (id.includes('node_modules') || !code.includes('reka-ui')) return null
      loadMap()
      return code.replace(
        /import\s*\{([^}]+)\}\s*from\s*['"]reka-ui['"][ \t]*;?/g,
        (match, specifiers: string) => {
          const lines: string[] = []
          for (const spec of specifiers.split(',').map((s) => s.trim()).filter(Boolean)) {
            if (spec.startsWith('type ')) continue
            const [orig, alias] = spec.split(/\s+as\s+/).map((p) => p.trim())
            const entry = exportMap.get(orig)
            if (!entry) return match
            const local = alias || orig
            lines.push(`import { ${entry.imported} as ${local} } from '${entry.file}';`)
          }
          return lines.join('\n')
        },
      )
    },
  }
}

export default defineConfig({
  base: './',
  plugins: [lucideDirectImports(), rekaDirectImports(), vue(), tailwindcss()],
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },
  server: {
    port: 5173,
    proxy: {
      '/api': {
        target: 'http://127.0.0.1:9898',
        changeOrigin: true,
      },
      '/healthz': {
        target: 'http://127.0.0.1:9898',
        changeOrigin: true,
      },
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
  },
})
