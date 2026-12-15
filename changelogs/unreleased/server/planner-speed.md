### Performance

- Server: live mode on the Mac answers sooner. Its planner no longer thinks
  before each reply (`[voice] planner_thinking`, off by default), reads only
  the part of a long element list that matches what was said (`look more`
  shows the rest), and writes the whole plan at once, asking the model again
  only when a step fails, a click changes nothing or it needs to look.
- Server: opening an app or a site, closing the browser tab in front, scrolling,
  going back or forward, and searching the site in front run on the Mac with
  no model. "Read this" in Chrome reads the page before the first reply.

### Fixed

- Server: live mode closes a tab only when a browser is in front, and says
  so when the tab did not close.
