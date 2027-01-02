/** 表单共享校验。 */

export function isHttpUrl(value: string): boolean {
  const text = (value ?? '').trim()
  if (!text) return false
  try {
    const url = new URL(text)
    return (url.protocol === 'http:' || url.protocol === 'https:') && url.hostname.length > 0
  } catch {
    return false
  }
}
