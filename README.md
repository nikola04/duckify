[![Desktop release](https://github.com/nikola04/duckify/actions/workflows/desktop-release.yml/badge.svg)](https://github.com/nikola04/duckify/actions/workflows/desktop-release.yml)

# Duckify

A native desktop Spotify client for macOS and Windows, written in Rust with a GPUI interface. Music plays directly on your computer, through the built-in player or Spotify Soloist.

## Known limitations

When your music plays on another device, such as a phone:

- Changing shuffle, turning on repeat one or removing a song in Duckify does not change the queue that the device already has.
- After Duckify restarts with shuffle on, the order on the device and in Duckify can differ.
- If the device disconnects in the middle of a song, Duckify does not continue from where the device stopped.
- After Duckify restarts, songs you heard on the device no longer count when shuffle avoids recent songs.
