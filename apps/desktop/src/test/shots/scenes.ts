// Every screen the screenshot tool captures. A scene is a starting set of fake data plus the clicks and keys that reach the view. The page
// runs the steps itself, so Playwright and WebKitGTK's WebDriver drive it the same way.

/** `click`/`hover`/`wait` take a CSS selector; `press` takes the visible text or accessible name of a button, tab, link or menu item. */
export type Step =
  | { click: string }
  | { press: string }
  | { key: string; meta?: boolean; shift?: boolean }
  | { hover: string }
  /** A pointer click at the middle of the element, as on the page text (pointerdown, pointerup, click). */
  | { tap: string }
  | { wait: string }
  | { pause: number };

export interface Scene {
  name: string;
  /** Data set of the fake backend. */
  data?: "full" | "empty" | "fresh" | "job" | "download" | "failed";
  steps?: Step[];
}

export const DOC_TITLE = "Định tuyến thưa cho dịch tài liệu hiệu quả";

/** A span inside a paragraph of the translated page. */
const CARD_PARAGRAPH = "[data-pane-scroll=dst] .textLayer span:nth-of-type(8)";

const OTHER_PARAGRAPH = "[data-pane-scroll=dst] .textLayer span:nth-of-type(3)";

const openDoc: Step[] = [{ press: DOC_TITLE }, { wait: ".textLayer span" }, { pause: 800 }];

const openTranslate: Step[] = [
  { wait: "li[data-status=new] [aria-haspopup=menu]" },
  { click: "li[data-status=new] [aria-haspopup=menu]" },
  { press: "Dịch…" },
  { wait: "[role=dialog] [data-slot=dialog-footer] button:last-child" },
  { pause: 800 },
];

const openSettings: Step[] = [{ key: ",", meta: true }, { wait: "[role=dialog]" }, { pause: 600 }];

/** Translate a document that has no translation yet: ends on the Queue screen. */
const startJob: Step[] = [
  { wait: "li[data-status=new] [aria-haspopup=menu]" },
  { click: "li[data-status=new] [aria-haspopup=menu]" },
  { press: "Dịch…" },
  { wait: "[role=dialog] [data-slot=dialog-footer] button:last-child:not(:disabled)" },
  { pause: 400 },
  { click: "[role=dialog] [data-slot=dialog-footer] button:last-child" },
];

/** One scene per panel of the reading screen (the contents panel is what "reader" shows). */
function panelScenes(): Scene[] {
  const panels = [
    ["search", "Tìm trong tài liệu"],
    ["pages", "Ảnh các trang"],
    ["report", "Thông tin bản dịch"],
    ["glossary", "Thuật ngữ"],
    ["notes", "Highlight và ghi chú"],
    ["chat", "Hỏi AI"],
  ];
  return panels.map(([id, name]) => ({ name: `reader-${id}`, steps: [...openDoc, { press: name }, { pause: 800 }] }));
}

export const SCENES: Scene[] = [
  // covers below the fold of a short window are not drawn, so wait for the items and give the images a moment
  { name: "library", steps: [{ wait: "ul[aria-label] li:nth-child(2)" }, { pause: 1500 }] },
  {
    name: "library-relink",
    steps: [
      { click: "li[data-status=missing_pdf] [aria-haspopup=menu]" },
      { press: "Tìm lại file gốc…" },
      { wait: "[role=dialog]" },
      { pause: 400 },
    ],
  },
  { name: "library-empty", data: "empty" },
  { name: "notes", steps: [{ press: "Sổ tay" }, { pause: 1500 }] },
  { name: "palette", steps: [{ key: "k", meta: true }, { wait: "[role=dialog] [role=option]" }, { pause: 600 }] },
  { name: "queue-empty", steps: [{ press: "Hàng đợi" }, { pause: 300 }] },
  { name: "queue", data: "job", steps: [...startJob, { wait: "section[aria-label^='Đang dịch'] img" }, { pause: 800 }] },
  { name: "queue-download", data: "download", steps: [...startJob, { wait: "section[aria-label^='Đang dịch'] img" }, { pause: 800 }] },
  { name: "queue-failed", data: "failed", steps: [...startJob, { wait: "[role=alert]" }, { pause: 800 }] },
  {
    name: "queue-mini",
    data: "job",
    steps: [...startJob, { wait: "section[aria-label^='Đang dịch']" }, { press: "Thư viện" }, { pause: 800 }],
  },
  { name: "reader", steps: openDoc },
  ...panelScenes(),
  {
    name: "reader-report-plan",
    steps: [
      { press: "Cẩm nang thiết kế hệ phân tán, ấn bản mở rộng dành cho người vận hành" },
      { wait: ".textLayer span" },
      { press: "Thông tin bản dịch" },
      { press: "Từng bước và từng lần chạy" },
      { pause: 800 },
    ],
  },
  {
    name: "reader-report-review",
    steps: [{ press: "Tối ưu truy vấn cơ sở dữ liệu" }, { wait: ".textLayer span" }, { press: "Thông tin bản dịch" }, { pause: 800 }],
  },
  { name: "reader-hint", steps: [...openDoc, { wait: "[role=note] button" }, { pause: 500 }] },
  {
    name: "reader-card-switch",
    steps: [
      ...openDoc,
      { tap: CARD_PARAGRAPH },
      { wait: "[role=dialog] [data-quote=dst]" },
      { pause: 400 },
      { tap: OTHER_PARAGRAPH },
      { pause: 800 },
    ],
  },
  { name: "reader-card", steps: [...openDoc, { tap: CARD_PARAGRAPH }, { wait: "[role=dialog] [data-quote=dst]" }, { pause: 800 }] },
  {
    name: "reader-card-note",
    steps: [...openDoc, { tap: CARD_PARAGRAPH }, { press: "Ghi chú" }, { wait: "[role=dialog] textarea" }, { pause: 500 }],
  },
  {
    name: "reader-card-explain",
    steps: [...openDoc, { tap: CARD_PARAGRAPH }, { press: "Giải thích" }, { wait: "[role=dialog] [data-status=done]" }, { pause: 500 }],
  },
  { name: "reader-translation", steps: [...openDoc, { click: "[aria-label='Cách xem'] > :last-child" }, { pause: 1000 }] },
  {
    name: "reader-untranslated",
    steps: [{ press: "An Older Technical Report" }, { wait: ".textLayer span" }, { wait: "img[src^='blob:']" }, { pause: 800 }],
  },
  { name: "stats", steps: [{ press: "Thống kê" }, { pause: 500 }] },
  { name: "translate", steps: openTranslate },
  { name: "translate-pick", steps: [...openTranslate, { press: "Chọn trang" }, { pause: 400 }] },
  { name: "settings", steps: openSettings },
  { name: "settings-app", steps: [...openSettings, { press: "Ứng dụng" }, { pause: 300 }] },
  { name: "shortcuts", steps: [{ key: "/", meta: true }, { wait: "[role=dialog]" }, { pause: 400 }] },
  {
    name: "onboarding-try",
    steps: [...openSettings, { press: "Ứng dụng" }, { press: "Mở hướng dẫn" }, { press: "Giữ nguyên" }, { pause: 2000 }],
  },
  { name: "onboarding", data: "fresh", steps: [{ pause: 400 }] },
  {
    name: "onboarding-key",
    data: "fresh",
    steps: [{ press: "API key hoặc AI trên máy" }, { pause: 600 }],
  },
];
