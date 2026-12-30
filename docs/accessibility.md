# Accessibility

Every page of the app meets WCAG 2.2 AA. Only a small part is checked by a machine; the rest is a human read (UX specialist, Reviewer).

## What is checked

`web/tests/image-gallery.test.ts` runs axe-core on the open image gallery. No check scans whole pages, colour contrast or keyboard order.

## Manual pass for a UI change

- Sign in and use the changed page with the keyboard only: every stop shows an outline, the skip link reaches `main#main`.
- Check both themes for contrast.
- Check zoom and reflow at 400 %, meaningful alt text, reading order and plain language.

Fix violations in the component; never disable a rule.
