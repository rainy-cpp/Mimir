/** 确定性声波条高度（不随重渲染抖动）。 */

export function buildWaveBars(count = 64, seed = 17): number[] {
  const total = Math.max(1, Math.floor(count))
  const heights: number[] = []
  let state = (seed * 9301 + 49297) % 233280
  for (let index = 0; index < total; index += 1) {
    state = (state * 9301 + 49297) % 233280
    const noise = state / 233280
    const swell = 0.55 + 0.45 * Math.sin((index / total) * Math.PI * 2.4 + 0.6)
    const ripple = 0.5 + 0.5 * Math.sin(index * 0.85 + 0.3)
    const raw = 0.16 + 0.58 * swell * (0.45 + 0.55 * noise) + 0.18 * ripple
    heights.push(Math.round(Math.max(14, Math.min(100, raw * 100))))
  }
  return heights
}
