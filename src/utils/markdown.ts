/**
 * 极简、安全的 Markdown → HTML 渲染器（零依赖）。
 *
 * 安全策略：
 * 1. 先把整段源文本做 HTML 转义，再解析 Markdown 语法 —— 原始 HTML（`<script>`、
 *    `<img onerror=...>` 等）永远只会作为纯文本展示，不会被浏览器执行；
 * 2. 链接只接受 `http://` / `https://`，`javascript:` / `data:` 等协议保留为普通文本；
 *    链接属性值全部来自转义后的文本，并统一附加 `target="_blank"` 与 `rel="noopener noreferrer"`；
 * 3. 代码块 / 行内代码内容不参与任何行内格式替换。
 *
 * 支持：ATX 标题（#–####）、粗体、斜体、行内代码、围栏代码块、无序/有序列表、
 * 引用、水平线、GFM 表格、链接、段落内换行。斜杠指令、emoji 与中文原样保留。
 */

const ESCAPE_MAP: Record<string, string> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&#39;',
}

/** HTML 转义（文本与属性值通用）。 */
function escapeHtml(input: string): string {
  return String(input ?? '').replace(/[&<>"']/g, (char) => ESCAPE_MAP[char] ?? char)
}

interface InlineContext {
  tokens: string[]
}

/** 用占位符暂存已生成的 HTML 片段，避免被后续的粗体/斜体规则二次改写。 */
function stash(context: InlineContext, html: string): string {
  const index = context.tokens.push(html) - 1
  return `\u0000${index}\u0000`
}

/** 只处理粗体与斜体（用于链接文字等不需要再次解析链接的场景）。 */
function applyEmphasis(text: string): string {
  return text
    .replace(/\*\*\*(?=\S)([^\n]*?\S)\*\*\*/g, '<strong><em>$1</em></strong>')
    .replace(/\*\*(?=\S)([^\n]*?\S)\*\*/g, '<strong>$1</strong>')
    .replace(/(^|[^*])\*(?=\S)([^*\n]*?\S)\*(?!\*)/g, '$1<em>$2</em>')
}

/**
 * 行内解析：行内代码 → 链接 → 粗体 → 斜体。
 * 入参必须是已经 HTML 转义过的文本。
 */
function renderInline(text: string, context: InlineContext): string {
  let out = text.replace(/`([^`\n]+)`/g, (_match, code: string) =>
    stash(context, `<code>${code}</code>`),
  )
  out = out.replace(
    /\[([^\]\n]+)\]\((https?:\/\/[^\s)]+)\)/gi,
    (_match, label: string, url: string) =>
      stash(
        context,
        `<a href="${url}" target="_blank" rel="noopener noreferrer">${applyEmphasis(label)}</a>`,
      ),
  )
  return applyEmphasis(out)
}

/** 按创建顺序倒序还原占位符：后创建的片段可能内嵌先创建的片段（如链接里的行内代码）。 */
function restoreTokens(html: string, tokens: string[]): string {
  let out = html
  for (let index = tokens.length - 1; index >= 0; index -= 1) {
    out = out.split(`\u0000${index}\u0000`).join(tokens[index] ?? '')
  }
  return out
}

function isBlank(line: string): boolean {
  return /^\s*$/.test(line)
}

function matchHeading(line: string): { level: number; text: string } | null {
  const match = /^\s{0,3}(#{1,4})\s+(.+?)\s*$/.exec(line)
  if (!match) return null
  return {
    level: (match[1] ?? '#').length,
    text: (match[2] ?? '').replace(/\s+#+\s*$/, ''),
  }
}

function isHorizontalRule(line: string): boolean {
  return /^\s{0,3}(?:(?:-\s*){3,}|(?:\*\s*){3,}|(?:_\s*){3,})$/.test(line)
}

function matchFence(line: string): { language: string } | null {
  const match = /^\s{0,3}```\s*([A-Za-z0-9_+-]+)?\s*$/.exec(line)
  if (!match) return null
  return { language: (match[1] ?? '').toLowerCase() }
}

function isFenceClose(line: string): boolean {
  return /^\s{0,3}```\s*$/.test(line)
}

function matchUnorderedItem(line: string): string | null {
  const match = /^\s{0,3}[-*+]\s+(.+)$/.exec(line)
  return match ? (match[1] ?? '') : null
}

function matchOrderedItem(line: string): string | null {
  const match = /^\s{0,3}\d{1,3}[.)]\s+(.+)$/.exec(line)
  return match ? (match[1] ?? '') : null
}

function matchQuote(line: string): string | null {
  // 源文本先整体转义，因此 Markdown 的 ">" 引用标记此时是 "&gt;"。
  const match = /^\s{0,3}&gt;\s?(.*)$/.exec(line)
  return match ? (match[1] ?? '') : null
}

const TABLE_SEPARATOR_RE = /^\s*\|?\s*:?-{3,}:?\s*(?:\|\s*:?-{3,}:?\s*)+\|?\s*$/

function splitTableRow(line: string): string[] {
  let row = line.trim()
  if (row.startsWith('|')) row = row.slice(1)
  if (row.endsWith('|')) row = row.slice(0, -1)
  return row.split('|').map((cell) => cell.trim())
}

function isTableStart(lines: string[], index: number): boolean {
  const header = lines[index]
  const separator = lines[index + 1]
  if (header === undefined || separator === undefined) return false
  if (!header.includes('|')) return false
  if (!TABLE_SEPARATOR_RE.test(separator)) return false
  return splitTableRow(header).length === splitTableRow(separator).length
}

function isBlockStart(lines: string[], index: number): boolean {
  const line = lines[index]
  if (line === undefined || isBlank(line)) return false
  return (
    matchHeading(line) !== null ||
    matchFence(line) !== null ||
    isHorizontalRule(line) ||
    matchQuote(line) !== null ||
    matchUnorderedItem(line) !== null ||
    matchOrderedItem(line) !== null ||
    isTableStart(lines, index)
  )
}

/**
 * 把 Markdown 文本渲染成安全的 HTML 字符串。
 * 空输入返回空字符串；所有原始 HTML 都被转义为纯文本。
 */
export function renderMarkdown(source: string): string {
  if (typeof source !== 'string') return ''
  const normalized = source
    .replace(/\r\n?/g, '\n')
    .split('\u0000')
    .join('')
    .replace(/^\n+|\n+$/g, '')
  if (!normalized.trim()) return ''

  // 关键安全步骤：先整体转义，再解析 Markdown。之后的每一行都是已转义文本。
  const lines = escapeHtml(normalized).split('\n')
  const context: InlineContext = { tokens: [] }
  const blocks: string[] = []
  let index = 0

  while (index < lines.length) {
    const line = lines[index] ?? ''

    if (isBlank(line)) {
      index += 1
      continue
    }

    // 围栏代码块
    const fence = matchFence(line)
    if (fence) {
      const codeLines: string[] = []
      index += 1
      while (index < lines.length && !isFenceClose(lines[index] ?? '')) {
        codeLines.push(lines[index] ?? '')
        index += 1
      }
      if (index < lines.length) index += 1 // 跳过结束围栏（缺失时按到文末处理）
      const languageClass = fence.language ? ` class="language-${fence.language}"` : ''
      blocks.push(`<pre><code${languageClass}>${codeLines.join('\n')}</code></pre>`)
      continue
    }

    // ATX 标题
    const heading = matchHeading(line)
    if (heading) {
      const level = Math.min(4, Math.max(1, heading.level))
      blocks.push(`<h${level}>${renderInline(heading.text, context)}</h${level}>`)
      index += 1
      continue
    }

    // 水平线
    if (isHorizontalRule(line)) {
      blocks.push('<hr>')
      index += 1
      continue
    }

    // 引用
    if (matchQuote(line) !== null) {
      const quoteLines: string[] = []
      while (index < lines.length) {
        const quoted = matchQuote(lines[index] ?? '')
        if (quoted === null) break
        quoteLines.push(renderInline(quoted, context))
        index += 1
      }
      blocks.push(`<blockquote><p>${quoteLines.join('<br>')}</p></blockquote>`)
      continue
    }

    // 表格（可选支持；表头 + 分隔行 + 若干数据行）
    if (isTableStart(lines, index)) {
      const headerCells = splitTableRow(line)
      const columnCount = headerCells.length
      const head = headerCells.map((cell) => `<th>${renderInline(cell, context)}</th>`).join('')
      index += 2
      const bodyRows: string[] = []
      while (index < lines.length) {
        const rowLine = lines[index] ?? ''
        if (isBlank(rowLine) || !rowLine.includes('|')) break
        if (matchFence(rowLine) !== null || matchHeading(rowLine) !== null) break
        const cells = splitTableRow(rowLine)
        const normalizedCells = Array.from(
          { length: columnCount },
          (_item, cellIndex) => cells[cellIndex] ?? '',
        )
        bodyRows.push(
          `<tr>${normalizedCells
            .map((cell) => `<td>${renderInline(cell, context)}</td>`)
            .join('')}</tr>`,
        )
        index += 1
      }
      const body = bodyRows.length > 0 ? `<tbody>${bodyRows.join('')}</tbody>` : ''
      blocks.push(`<table><thead><tr>${head}</tr></thead>${body}</table>`)
      continue
    }

    // 无序列表
    if (matchUnorderedItem(line) !== null) {
      const items: string[] = []
      while (index < lines.length) {
        const item = matchUnorderedItem(lines[index] ?? '')
        if (item === null) break
        items.push(`<li>${renderInline(item, context)}</li>`)
        index += 1
      }
      blocks.push(`<ul>${items.join('')}</ul>`)
      continue
    }

    // 有序列表
    if (matchOrderedItem(line) !== null) {
      const items: string[] = []
      while (index < lines.length) {
        const item = matchOrderedItem(lines[index] ?? '')
        if (item === null) break
        items.push(`<li>${renderInline(item, context)}</li>`)
        index += 1
      }
      blocks.push(`<ol>${items.join('')}</ol>`)
      continue
    }

    // 段落：连续的非块级行，用 <br> 保留单换行
    const paragraphLines: string[] = []
    while (index < lines.length) {
      const current = lines[index] ?? ''
      if (isBlank(current)) break
      if (paragraphLines.length > 0 && isBlockStart(lines, index)) break
      if (paragraphLines.length === 0 && isBlockStart(lines, index)) break
      paragraphLines.push(renderInline(current.trim(), context))
      index += 1
    }
    if (paragraphLines.length > 0) {
      blocks.push(`<p>${paragraphLines.join('<br>')}</p>`)
      continue
    }

    // 兜底：理论上不会走到这里，避免死循环。
    blocks.push(`<p>${renderInline(line.trim(), context)}</p>`)
    index += 1
  }

  return restoreTokens(blocks.join('\n'), context.tokens)
}
