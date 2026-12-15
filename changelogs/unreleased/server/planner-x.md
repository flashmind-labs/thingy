### Fixed

- Server: in live mode, "close this tab" closes the front tab again, even when the request
  starts with "No," or the last request also closed one.
- Server: live mode shows one short result instead of every draft line it wrote run
  together.
- Server: live mode no longer gives up after a few attempts with "Thingy could not finish
  this"; it keeps going until it is done or you stop it.
- Server: live mode finds a post by an author whose name speech misheard, such as "Marla"
  for "Marlowe", together with that post's Like control.
- Server: live mode looks at the screen and asks which post you mean before liking "this
  tweet" when several are in view, and no longer reports a click as having changed a Like
  box it never touched.
- Server: live mode brings back a browser that is already open instead of opening the
  site again.
