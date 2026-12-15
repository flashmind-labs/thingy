### Changed

- Desktop (macOS): when Thingy clicks or scrolls on the Mac, your pointer
  stays where you left it. It presses the element through accessibility, or
  sends the click to that app's window alone, instead of moving the pointer
  and clicking for real.
- Desktop (macOS): typing through accessibility checks that the text showed
  up in the field, and sets the field's whole text when the app ignores the
  selection, before falling back to typing keys. Return and Escape use the
  focused field's own confirm and cancel when it has them.
