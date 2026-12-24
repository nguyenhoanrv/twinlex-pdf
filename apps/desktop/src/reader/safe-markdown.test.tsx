import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { SafeMarkdown } from "./safe-markdown";

const html = (text: string) => renderToStaticMarkup(<SafeMarkdown text={text} />);

describe("SafeMarkdown never renders model output as HTML", () => {
  it("shows raw HTML as text", () => {
    const out = html('<img src=x onerror="alert(1)"> và <script>alert(2)</script>');
    expect(out).not.toContain("<img");
    expect(out).not.toContain("<script");
    expect(out).toContain("&lt;img src=x onerror=&quot;alert(1)&quot;&gt;");
    expect(out).toContain("&lt;script&gt;alert(2)&lt;/script&gt;");
  });

  it("shows links as their label only, never as <a>", () => {
    const out = html("Xem [bấm vào đây](javascript:alert(1)) và [trang](https://evil.example)");
    expect(out).not.toContain("<a");
    expect(out).not.toContain("href");
    expect(out).not.toContain("javascript:");
    expect(out).toContain("bấm vào đây");
    expect(out).toContain("trang");
  });

  it("never loads images: only the alt text is shown", () => {
    const out = html("![](http://tracker.example/p.png) ![logo](data:image/png;base64,AAAA)");
    expect(out).not.toContain("<img");
    expect(out).not.toContain(" src=");
    expect(out).not.toContain("tracker.example");
    expect(out).toContain("logo");
  });

  it("does not let HTML hide inside markdown constructs", () => {
    const out = html('**<b onmouseover="x">đậm</b>** `<iframe>` > <svg onload=1>\n\n```\n<style>*{}</style>\n```');
    for (const tag of ["<b ", "<iframe", "<svg", "<style"]) expect(out).not.toContain(tag);
  });

  it("renders the supported markdown", () => {
    const out = html(
      "# Tiêu đề\n\nĐoạn có **đậm**, *nghiêng* và `mã`.\nDòng hai.\n\n- một\n- hai\n\n1. a\n2. b\n\n> trích\n\n```\ncode\n```",
    );
    expect(out).toContain("<p><strong>Tiêu đề</strong></p>");
    expect(out).toContain("<strong>đậm</strong>");
    expect(out).toContain("<em>nghiêng</em>");
    expect(out).toContain("<code>mã</code>");
    expect(out).toContain("<br/>");
    expect(out).toMatch(/<ul[^>]*>\s*<li>một<\/li>\s*<li>hai<\/li>\s*<\/ul>/);
    expect(out).toMatch(/<ol[^>]*>\s*<li>a<\/li>\s*<li>b<\/li>\s*<\/ol>/);
    expect(out).toMatch(/<blockquote[^>]*>\s*<p>trích<\/p>\s*<\/blockquote>/);
    expect(out).toMatch(/<pre><code>code\s*<\/code><\/pre>/);
  });

  it("keeps snake_case and lone markers as plain text", () => {
    const out = html("a_b_c và 2 * 3 và \\*không nghiêng\\*");
    expect(out).not.toContain("<em");
    expect(out).toContain("a_b_c và 2 * 3 và *không nghiêng*");
  });

  it("copes with half-streamed markdown", () => {
    expect(() => html("**chưa đóng\n```\nmã đang chạy")).not.toThrow();
    expect(html("```\nmã")).toMatch(/<pre><code>mã\s*<\/code><\/pre>/);
    expect(html("[nhãn](chưa đóng")).toContain("[nhãn](chưa đóng");
    expect(html("**đậm nửa vời")).toContain("đậm nửa vời");
  });

  it("renders GFM tables as plain table tags", () => {
    const out = html("| a | b |\n|---|---|\n| 1 | 2 |");
    expect(out).toMatch(/<table><thead><tr><th>a<\/th><th>b<\/th><\/tr><\/thead><tbody><tr><td>1<\/td><td>2<\/td><\/tr><\/tbody><\/table>/);
  });

  it("shows autolinks as text and never creates an href, even for javascript:", () => {
    const out = html("https://evil.example và <https://evil2.example> và [x](javascript:alert(1)) và www.evil3.example");
    expect(out).not.toContain("<a");
    expect(out).not.toContain("href");
    expect(out).toContain("https://evil.example");
  });

  it("creates no id, input or hr from footnotes, task lists or rules", () => {
    const out = html("Câu[^1] có chú thích.\n\n[^1]: nội dung chú thích\n\n- [x] xong\n- [ ] chưa\n\n---\n\nhết");
    expect(out).not.toContain(" id=");
    expect(out).not.toContain("<input");
    expect(out).not.toContain("<hr");
    expect(out).not.toContain("<section");
    expect(out).toContain("xong");
    expect(out).toContain("nội dung chú thích");
  });

  it("drops every parser-made attribute: no id, style, align or data attribute survives", () => {
    const out = html("| a |\n|:-:|\n| 1 |\n\n```js\nx\n```\n\nCâu[^1]\n\n[^1]: chú thích\n\n- [x] việc");
    const inner = out.replace("<div>", "");
    expect(inner).not.toMatch(/\s(id|style|align|data-[a-z-]+|aria-[a-z-]+|href|src)=/);
  });

  it("turns every heading level into a bold paragraph", () => {
    for (const level of [1, 2, 3, 4, 5, 6]) {
      const out = html(`${"#".repeat(level)} Giả dạng thông báo`);
      expect(out).toBe("<div><p><strong>Giả dạng thông báo</strong></p></div>");
    }
  });

  it("keeps single newlines as line breaks", () => {
    expect(html("dòng một\ndòng hai")).toContain("dòng một<br/>");
  });
});

describe("SafeMarkdown citation markers (opt-in)", () => {
  const citations = { known: new Set([1, 2]), render: (n: number) => <button key={n}>tr.{n}</button> };
  const cited = (text: string) => renderToStaticMarkup(<SafeMarkdown text={text} citations={citations} />);

  it("turns known markers into the caller's element, never inside code, unknown numbers stay text", () => {
    const out = cited("Xem [1] và [1, 2]; số lạ [9] và [1, 9]; mã `[2]`.\n\n```\n[1]\n```");
    expect(out.match(/<button>/g)).toHaveLength(3);
    expect(out).toContain("số lạ [9] và [1, 9]");
    expect(out).toContain("<code>[2]</code>");
    expect(out).toContain("[1]\n</code>");
  });

  it("off by default: markers and a literal cite tag stay text", () => {
    expect(html("Xem [1] <cite>x</cite>")).toBe(renderToStaticMarkup(<SafeMarkdown text="Xem [1] <cite>x</cite>" />));
    expect(html("Xem [1]")).not.toContain("<button");
    expect(cited("<cite>[1]</cite>")).toContain("&lt;cite&gt;");
  });
});
