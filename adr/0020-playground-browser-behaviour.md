# 0020. Playground browser behaviour and its tests

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

The playground lives inside the docs theme, which has its own shortcuts and toolbar, and runs on browsers with different full screen and keyboard APIs. Its browser checks run on shared CI runners, where GitHub rate limits and service workers interfere with stubs.

## Decisions

- In presentation mode the playground locks the Escape key (Keyboard Lock API), so Chrome lets Escape reach the page to close suggestions, while holding Escape still exits full screen. [docs/assets/playground/playground.js:286](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/playground.js#L286)
- Without Keyboard Lock (Safari, Firefox) any Escape exits full screen, so the playground keeps presenting when the exit came from an Escape meant for the editor. [docs/assets/playground/playground.js:765](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/playground.js#L765)
- When the Fullscreen API is unavailable (iPhone), errors are swallowed and presentation mode still covers the page with CSS. [docs/assets/playground/playground.js:291](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/playground.js#L291)
- Key events from the Monaco editor are stopped at the playground root, because the docs theme's shortcuts (`.` next page, `s` search) take keys from anything but form fields, and Monaco types into a plain element. [docs/assets/playground/playground.js:770](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/playground.js#L770)
- Playground menus are popovers in the top layer, so the scrolling toolbar does not clip them, and are positioned by hand to follow their button and stay within the playground. [docs/assets/playground/playground.js:1048](https://github.com/jirikuncar/sqlty/blob/92f4106/docs/assets/playground/playground.js#L1048)
- The playground browser checks stub `api.github.com`, because the docs theme's repository facts call the GitHub API, which rate limits shared CI runners with 403s. [scripts/check_playground.py:38](https://github.com/jirikuncar/sqlty/blob/92f4106/scripts/check_playground.py#L38)
- GitHub Pages reports a custom domain's `page_url` as `http://`, which the browser upgrades to `https://` via HSTS, so the check resolves the URL on a separate page whose storage stays out of the checks. [scripts/check_playground.py:55](https://github.com/jirikuncar/sqlty/blob/92f4106/scripts/check_playground.py#L55)
- The releases check blocks service workers, because Playwright routes never see requests a service worker answers, so the npm and GitHub stubs would be bypassed. [scripts/check_playground.py:283](https://github.com/jirikuncar/sqlty/blob/92f4106/scripts/check_playground.py#L283)
- The presentation test waits for `fullscreenchange` or `fullscreenerror` (or 2 s) after the click and key, because a late full screen change would end the next presentation and make the test flaky. [scripts/check_playground.py:546](https://github.com/jirikuncar/sqlty/blob/92f4106/scripts/check_playground.py#L546)
- Precise coverage is taken before every `page.goto`, because V8 attributes a script's counts to the last page that holds it; navigating first would lose them. [scripts/check_playground.py:835](https://github.com/jirikuncar/sqlty/blob/92f4106/scripts/check_playground.py#L835)

## Consequences

A change to keyboard or full screen handling is tried in Chrome, Safari and Firefox. Browser checks never reach the real GitHub or npm APIs.
