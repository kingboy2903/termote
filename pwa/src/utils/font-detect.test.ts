import { afterEach, describe, expect, it } from 'vitest'
import { installedFonts, resetFontsForTest } from './font-detect'

afterEach(resetFontsForTest)

// A canvas whose text is wider only in a font the device "has"
function docWith(has: string[]): Document {
  const ctx = {
    font: '',
    measureText() {
      return {
        width: has.some((f) => this.font.includes(`"${f}"`)) ? 120 : 100,
      }
    },
  }
  return {
    createElement: () => ({ getContext: () => ctx }),
  } as unknown as Document
}

describe('installedFonts', () => {
  it('keeps the names drawn wider or narrower than the fallbacks', () => {
    expect(
      installedFonts(['Inter', 'Nope', 'Roboto'], docWith(['Inter', 'Roboto'])),
    ).toEqual(['Inter', 'Roboto'])
  })

  it('finds none without a canvas', () => {
    const doc = {
      createElement: () => ({ getContext: () => null }),
    } as unknown as Document
    expect(installedFonts(['Inter'], doc)).toEqual([])
  })
})
