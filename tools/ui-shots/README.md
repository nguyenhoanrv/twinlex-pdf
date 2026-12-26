# ui-shots

Screenshots and layout checks of `apps/desktop`. The page `apps/desktop/shots.html` runs the real app over a fake backend
(`apps/desktop/src/test/shots/`), so no app window and no Python core are needed.

```sh
npm ci --prefix tools/ui-shots
node tools/ui-shots/shoot.mjs --out /tmp/shots                      # every scene, light and dark, Playwright WebKit
node tools/ui-shots/shoot.mjs --check --size 420x560 --scene reader  # layout checks only for one scene
xvfb-run node tools/ui-shots/shoot.mjs --check --engine webkitgtk    # Linux: the system's WebKitGTK (package webkit2gtk-driver)
node tools/ui-shots/shoot.mjs --check --engine chromium --channel msedge  # Windows: same engine family as WebView2
```

Add a scene in `apps/desktop/src/test/shots/scenes.ts`. A command the fake does not know is reported as a failure.

The screenshots are not compared pixel by pixel. They do not cover the window frame, drag and drop or system notifications.
