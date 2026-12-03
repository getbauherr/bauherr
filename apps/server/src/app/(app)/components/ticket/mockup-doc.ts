export const MOCKUP_SANDBOX_POLICY = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:"

const META = `<meta http-equiv="Content-Security-Policy" content="${MOCKUP_SANDBOX_POLICY}">`

export const sandboxedDoc = (html: string): string => `${META}${html}`
