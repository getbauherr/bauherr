const ZERO_WIDTH = '\u200b'

const CLOSING = /\b(clos(?:e|es|ed)|fix(?:es|ed)?|resolv(?:e|es|ed))(?!\u200b)(?=\W+\S*(?:#\d|https?:))/gi

const SYNTAX = /[\\`*_{}[\]()<>#!|~&]/g

const LIST_START = /^(\s*)([-+=]|\d+[.)])/

export const inert = (text: string): string =>
  text
    .replace(/\s+/g, ' ')
    .trim()
    .replace(/@(?!\u200b)/g, `@${ZERO_WIDTH}`)
    .replace(CLOSING, `$1${ZERO_WIDTH}`)

export const inertBlock = (text: string): string =>
  text
    .split(/\r?\n/)
    .map((line) => inert(line).replace(SYNTAX, '\\$&').replace(LIST_START, '$1\\$2'))
    .join('\n')
