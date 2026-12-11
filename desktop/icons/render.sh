#!/bin/sh
# Renders docs/logo.svg into the icons desktop/bundle.sh ships. Needs Chromium and Pillow. The
# results are committed, so this only needs running after the logo changes.
set -eu
cd "$(dirname "$0")"
${CHROMIUM:-chromium} --headless --disable-gpu --no-sandbox --hide-scrollbars --window-size=1024,1024 \
    --default-background-color=00000000 --screenshot="$PWD/logo.png" "file://$PWD/../../docs/logo.svg" 2>/dev/null
python3 - <<'PY'
from PIL import Image
logo = Image.open('logo.png').convert('RGBA')
assert logo.size == (1024, 1024) and logo.getpixel((0, 0))[3] == 0, 'expected a transparent 1024px render'
logo.resize((256, 256), Image.LANCZOS).save('kalipso.png')
logo.save('kalipso.ico', sizes=[(n, n) for n in (16, 24, 32, 48, 64, 128, 256)])
# macOS app icons sit in an 824px square centered on the 1024px canvas.
mac = Image.new('RGBA', (1024, 1024))
mac.paste(logo.resize((824, 824), Image.LANCZOS), (100, 100))
mac.save('kalipso.icns')
PY
rm logo.png
