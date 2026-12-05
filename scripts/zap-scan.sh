#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPORT_DIR="$ROOT_DIR/zap-reports"
mkdir -p "$REPORT_DIR"

TARGET_URL="${1:-}"

if [ -n "$TARGET_URL" ]; then
  echo "Running OWASP ZAP baseline scan against existing target: $TARGET_URL"
  docker run --rm --network host \
    -v "$REPORT_DIR:/zap/wrk:rw" \
    ghcr.io/zaproxy/zaproxy:stable \
    zap-baseline.py \
      -t "$TARGET_URL" \
      -a \
      -r zap-report.html \
      -w zap-report.md \
      -J zap-report.json || SCAN_EXIT=$?
else
  echo "Building isolated Marquee container and running OWASP ZAP baseline scan..."
  trap 'docker compose -f "$ROOT_DIR/docker-compose.zap.yml" down -v >/dev/null 2>&1 || true' EXIT
  docker compose -f "$ROOT_DIR/docker-compose.zap.yml" up --build --abort-on-container-exit --exit-code-from zap || SCAN_EXIT=$?
fi

echo ""
echo "Reports written to: $REPORT_DIR"
echo "  - HTML:     $REPORT_DIR/zap-report.html"
echo "  - Markdown: $REPORT_DIR/zap-report.md"
echo "  - JSON:     $REPORT_DIR/zap-report.json"

exit "${SCAN_EXIT:-0}"
