/** localStorage 安全封装：隐私模式或配额异常时绝不抛错。 */

export function readStorage(key: string): string | null {
  try {
    if (typeof window === 'undefined') return null
    return window.localStorage.getItem(key)
  } catch {
    return null
  }
}

export function writeStorage(key: string, value: string): void {
  try {
    if (typeof window === 'undefined') return
    window.localStorage.setItem(key, value)
  } catch {
    /* 存储不可用时静默降级，不阻塞主流程 */
  }
}

export function removeStorage(key: string): void {
  try {
    if (typeof window === 'undefined') return
    window.localStorage.removeItem(key)
  } catch {
    /* ignore */
  }
}
