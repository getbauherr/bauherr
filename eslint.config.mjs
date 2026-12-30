import tseslint from 'typescript-eslint'

export default tseslint.config(
  {
    ignores: ['**/node_modules/**', '.claude/**', '**/dist/**', 'web/e2e/results/**', 'docs/site/site/**'],
  },
  {
    name: 'web: tsc has noUnusedLocals; this rule flags schemas that only feed z.infer<typeof schema>',
    files: ['web/**/*.{ts,tsx}'],
    extends: [...tseslint.configs.recommended],
    rules: { '@typescript-eslint/no-unused-vars': 'off' },
  },
)
