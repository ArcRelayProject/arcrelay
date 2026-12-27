#!/bin/bash
set -euo pipefail

project_root="$(cd "$(dirname "$0")/.." && pwd)"

"${project_root}/scripts/macos-xcode-generate.sh"

cd "${project_root}"
open "${project_root}/gen/apple-macos/ArcRelay.xcodeproj"
