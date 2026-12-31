<p align="center">
  <img src="images/icon.png" width="128" height="128" alt="MetalAMP icon: a yellow lightning bolt">
</p>

<h1 align="center">MetalAMP</h1>

<p align="center">A fast audio player with a media library for Windows</p>

<p align="center">
  <a href="https://github.com/Fan4Metal/metalamp/releases/latest"><img src="https://img.shields.io/github/v/release/Fan4Metal/metalamp?label=release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/Windows-10%2B-0078D6" alt="Windows 10 or later">
  <img src="https://img.shields.io/badge/Rust-B7410E?logo=rust&logoColor=white" alt="Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>

<p align="center"><b>English</b> | <a href="README.ru.md">Русский</a></p>

MetalAMP is an audio player for Windows built around a media library: the music folders are scanned once, and the artists, the albums with their covers and the tracks are then shown at once and filtered as a search is typed. Playback uses the decoders of Windows itself (Media Foundation) and the WASAPI audio output, so the program is a single executable without additional libraries, and albums meant to be heard without pauses play without gaps.

![MetalAMP: the artists on the left, the covers of the albums, the tracks under them, the player bar on top with Amorphis' The Circle playing, and the playlist on the right with that track in amber](images/screenshot.png)

*Screenshot of version 0.1.0.*

## Features

- **A media library**: artists with their numbers of albums and tracks, a grid of album covers (or a table), the tracks; choosing an artist or a genre narrows the albums, an album the tracks; views narrow the library by rules, a genre or a folder, as Winamp's smart views (see [The library](#the-library) and [Views](#views)).
- **Fast**: a library of 4942 tracks is shown from its index in about 12 ms at start-up, and a check of its folders that finds nothing changed takes about 26 ms; a search narrows every pane in under a millisecond.
- **Gapless playback**: the next track is opened before the current one ends, and MP3 and AAC (M4A) files are cut to their music by the encoder's data in them (see [Playback](#playback)).
- **Formats**: MP3, AAC and ALAC (M4A, M4B), WMA and WAV, decoded by Media Foundation, as well as FLAC, Ogg Vorbis (OGG, OGA, also FLAC in Ogg), Opus, AIFF, Matroska and WebM audio (MKA, WEBM: Opus, Vorbis, FLAC or PCM inside; other codecs, such as AAC, through Media Foundation), Monkey's Audio (APE, versions 3.95 and later) and DSD (DSF and DFF, the latter also compressed with DST; converted to PCM at 88.2 kHz); M3U and M3U8 playlists.
- **CUE sheets**: an album ripped as one file with a `.cue` beside it or inside a FLAC or an APE is shown and played as its tracks, without a gap between them (see [The library](#the-library)).
- **Sound processing**: the same loudness for every track, a ten-band equalizer, an enhancer, crossfade and a limiter, all off by default (see [Sound processing](#sound-processing)).
- **External input**: what a streaming app plays into a virtual cable, heard through the sound processing and the visualizations, as Winamp's line in (see [External input](#external-input)).
- **Visualizations**: spectrum analyzers, ridges, wings, a spectrogram, synthwave, hyperspace, a space battle, a star gate, lightning, a vortex, fire, fireworks, a disco, an aurora, a New Year's Eve, a spring garden, a summer meadow, an autumn grove, a cloth, ripples, sound sand, liquid marble, ribbons, a waveform, an oscilloscope, a goniometer, the notes, a piano, guitar strings and a harp (see [Visualizations](#visualizations)).
- **A playlist** beside the library, kept between runs, saved playlists, and mixes picked from a genre or an artist that go on by themselves (see [The playlist](#the-playlist)).
- **Library statistics**: the numbers of tracks, albums, artists and genres, the length and size, the plays, the albums by year built of their covers, the tracks and artists played most, a calendar of the listening with the favourite hours and the album of each month, the albums not heard yet, and charts of the genres, the quality and more (see [Statistics](#statistics)).
- **Preparing an album**: the album's title without the edition, track numbers as `01`, the same album artist, year and genre in every file, the tags' unwanted parts removed, the cover's file (`folder.jpg`, `cover.jpg`…) and the same cover in every tag, the files and the folder renamed, as a preset of one's own says (see [Preparing an album](#preparing-an-album)).
- **Cover search**: an album's cover looked for on iTunes and Deezer, compared with the one it has and saved into the tags and the folder (see [Looking for a cover](#looking-for-a-cover)).
- **File info and tags**: every field of a track's tag, its cover and its audio properties, in a window opened by a click on the player's cover or `I`, where the tags of one file or of several are also edited (see [File info](#file-info)).
- **Mini player**: the cover, or a turning vinyl record, in a small window over the others (see [Mini player](#mini-player)).
- **One window**: files opened from Explorer go to the window already open; several selected and opened at once (`Enter`) replace the playlist in the order the folder's window shows them (by name on the desktop) and play from the first, however many there are.
- **File associations** with an icon for each type, offered by the installer.
- **English or Russian interface**: it follows the language of Windows and can be changed in the settings window (`F5`).
- **Portable**: the [portable archive](#installation) keeps its settings, the library index and the covers next to the program.
- **Privacy**: no network access beyond the optional update check (see [Update check and privacy](#update-check-and-privacy)).

## Installation

The installer and the portable archive are on the [Releases](https://github.com/Fan4Metal/metalamp/releases) page. Windows 10 version 1607 or later is required. The executables are not code-signed, so Windows SmartScreen may warn about an unknown publisher on first launch.

- **Installer**, `MetalAMP_<version>_Setup.exe`: needs no administrator rights; the program is placed in `%LOCALAPPDATA%\Programs\MetalAMP` and keeps its data in `%APPDATA%\MetalAMP\config`. It can register MetalAMP for audio files and playlists (MP3, FLAC, OGG, OPUS, M4A, AAC, WAV, AIFF, WMA, DSF, DFF, MKA, WEBM, APE, M3U, CUE), each type with its own icon; Windows lets only the user choose the default program, so the last page offers to open the Default apps settings. When the program is uninstalled, the uninstaller asks whether to delete its data as well.
- **Portable archive**, `MetalAMP_<version>_portable.zip`: the program in a `MetalAMP` folder, run without installation; its data is kept next to it, so it can be carried on a removable drive.

<details>
<summary>What the program keeps, and where</summary>

The installed program keeps its settings, the library index (`library.json`), the playlist (`playlist.m3u8`), the saved playlists (`playlists`), the plays and ratings (`stats.json`), the log of the plays (`history.jsonl`), the favourite albums (`favorites.json`), the loudness measurements (`loudness.json`), the lyrics found on LRCLIB (`lyrics`) and the cover thumbnails (`covers`) in `%APPDATA%\MetalAMP\config`.

The portable archive holds an empty `metalamp.json`. While that file is next to `metalamp.exe` and the folder is writable, the settings are kept in it and the rest beside it. Without the file, the program keeps them in `%APPDATA%\MetalAMP\config`, as the installed program does. The About window shows where the settings are kept.

</details>

## Usage

### The library

On the first start the window offers to add a music folder: its button, `Ctrl+Shift+O`, or **Add a folder…** in the folders' menu of the library bar. The library has three panes: the artists on the left, the albums (covers or a table) at the top right and the tracks under them; choosing an artist narrows the albums, an album the tracks. The search field (`Ctrl+F`) narrows all three panes as it is typed. A double click or `Enter` plays.

<details>
<summary>Reading the folders, the index, watching the folders</summary>

- **Folders**: the folders' button in the library bar lists the folders and removes one. The folders are read on a thread of their own: the tags of each file (title, artist, album artist, album, year, track and disc numbers, genre, length, bit rate) and, where a tag lacks something, what the folders say in the usual layout `Artist\(Year) Album\NN - Title.mp3`. The library fills as it is read; a first reading of 4942 MP3 files on a hard disk took about 50 seconds.
- **CUE sheets**: an album ripped as one file (an image) with a CUE sheet beside it is listed as the sheet's tracks in place of the file: their titles, artists, album, year and genre come from the sheet, what it lacks from the image's tag. Each track runs from its start in the sheet to the next track's, the gap before a track being the end of the one before, and the tracks follow one another without a gap. Sheets in UTF-8, UTF-16 and the ANSI code page of Windows are read; a sheet that names a WAV or APE file beside which lies a FLAC of the same name plays the FLAC. A FLAC image may hold its sheet itself, as a `CUESHEET` tag (foobar2000, EAC) or as a CUESHEET metadata block (`flac --cuesheet`); it is then listed as its tracks in the same way, and a `.cue` beside it takes precedence. The same applies to an APE image with a sheet in the `Cuesheet` field of its APEv2 tag. A block holds no titles: its tracks are numbered and take the album from the tag. A `.cue` opened, dropped or listed in an M3U playlist plays its tracks, and so does a dropped folder holding an image. The tags of a sheet's tracks are not edited and their album is not prepared: the sheet is not written; **Prepare an album from a folder…** declines a folder holding an image and says why.
- **Index**: the result is kept in an index, so later starts show the library at once and read again only the files whose size or time changed.
- **Watching**: the folders are watched while the program runs: files added, changed or removed are taken in about three seconds after the folders come to rest (a copied album is read once, at the end).
- **Reading again**: the bar's button reads the folders again by hand (a key can be given to it on the settings' Keyboard shortcuts page), for example after a disk is plugged in. **Read all the tags again** in the folders' menu reads every file, also those whose size and time did not change (a tagger may keep the files' time).

</details>

<details>
<summary>How albums are grouped and sorted</summary>

Albums are grouped by album artist (else artist) and album title, whatever the years of their tracks. When no track of a folder's album has an album artist, the artist does not split it: a compilation (at least three tracks by at least three artists, none with more than half of them) is filed under **Various Artists**, and an artist's album with guests ("A", "A feat. B", "A & C") under that artist; an album's year is the earliest of them. Editions of one album in folders of their own with different years (a Greatest Hits of 1990 and of 2005) are separate albums; the discs of one album in folders of their own stay one. In an album of several discs the track table numbers the tracks with the disc (`1-09`, `2-01`). Artists are sorted by name with numbers in their order, each artist's albums by year.

</details>

<details>
<summary>The panes, the columns, the search, plays and ratings</summary>

- **Artists**: the name, the number of albums and of tracks; **All** at the top shows the whole library.
- **Genres**: the switch over the left column, at the search's level, lists there in place of the artists the genres by what they belong to (metal, rock, electronic and so on), each with its albums and tracks; a triangle unfolds one to its genres. A choice narrows the albums and the tracks as an artist does. What a genre belongs to is worked out from its words (`Symphonic Power Metal` is metal), a tag of several genres (`New Age, Ambient`) counts in each; **Belongs to** in a genre's menu puts it elsewhere. The tags of the files are not changed.
- **Years**: the same switch lists the decades, each unfolding to its years, with their albums and tracks; an album belongs to the earliest year of its tracks, and those without a year are at the end. A choice narrows the albums and the tracks, and a mix can be played from a decade or a year as from a genre.
- **Playlists**: the same switch lists the saved playlists and those found in the library's folders (M3U, M3U8), with the number of their tracks and their length. One chosen shows its albums and, in its own order, its tracks; a double click opens it in place of the playlist and plays it. Its menu plays it next, adds it to the playlist, shows its file and deletes a saved one (into the recycle bin) or takes one of the library's folders out of the list, its file staying. The button under the list saves the current playlist under a name or to a file of one's choice. Files of a playlist outside the library are counted under the list and play when it is opened.
- **Genres in order**: the pencil under the genres opens a window that puts the genres in the tags in order. It lists the genres with something to see to (several genres in one tag, two spellings of one genre, `Other` or none at all, a bare `Metal` or `Rock`), or all of them, with their albums and tracks; a genre unfolds to its artists and albums, and each can become another genre. What follows from the library itself is offered with the reason beside it, and ticked where there is no doubt. Nothing is written before **Apply**; the genres written over are kept in a journal (`genres\<time>.json` next to the settings), from which **Take back** restores them. The replacements of whole genres can be kept for new albums: [Preparing an album](#preparing-an-album) then applies them.
- **Favourites**: an album is starred by **Add to favourites** in its menu and is marked with a star on its cover; the **★ Favourites** row under **All** shows the starred albums of every artist, the latest first. In the albums' table a starred album has a star in the first column; sorting by that column puts the favourites first. The row appears while any starred album is shown (a view of the library and the search narrow it as they narrow the artists). **Remove from favourites** in the album's menu takes the star away. An album keeps its star through a new reading of the library, its tags edited and its files renamed; the list is kept in `favorites.json` next to the settings.
- **Albums**: covers with the title and the year (or the artist), or a table with a star for a favourite album, the artist, title, year, number of tracks, genre, length and size; a button on the bar shows the view in use and switches to the other one (its right button lists both and sets the covers' size; so do `Ctrl` and the wheel over the covers). By default, a cover comes from the first track with an embedded picture, with the album's folder (`folder`, `cover`, `front`, `albumart`, JPEG or PNG) as a fallback. **Library → Covers → Source priority** can put the folder first; a missing or unreadable picture falls back to the other source. Thumbnails are kept in the `covers` folder.
- **Tracks**: number, title, length, album, year, artist, genre, bit rate, rating, plays, the day of the last play and the day the track came into the library (for the tracks of an older index and of a library's first reading, the file's time); the track playing is shown in the colour of the controls (by default).
- **Plays and ratings**: a play counts once a track has been heard for half its length or four minutes, whichever comes first (time actually heard: a seek or a pause does not count). Ratings of one to five stars are set by the right button's **Rating** menu. Plays and ratings are kept in `stats.json` next to the settings; the music's files are not written. The time of each play goes into a log beside it, `history.jsonl`, which the statistics are drawn from; it stays on the computer, and deleting the file with the program closed clears it.
- **Sorting the covers**: the row over them names what they are sorted by; a click on it lists the choices (the albums' table shares the sort; the artists, the genres, the years and the playlists each keep their own, as they do for the tracks), the arrow beside it turns the order round. The number of albums is at its right end.
- **Columns**: a click on a column's header sorts by that column, a second click reverses the order, a third returns to the library's order; a column's right edge is dragged to change its width (a double click on it fits the column to its longest text, as in Windows' lists); a column's header is dragged to another place to move the column, and the right button on the headers lists the columns to show or hide, with **Columns as they were**. The borders between the panes move too. Columns that do not fit in a pane scroll sideways (the scroll bar, or `Shift` with the mouse wheel).
- **Search**: every word must be found in the track's artist, album artist, album, title, genre or year; `Esc` clears it. The status line shows the number, the total length and the size of the tracks shown; its tooltip, the length to the second and how long the search took.
- **Letters**: typed with the pointer over the artists, they go to the first artist starting with them; the same letter again goes on to the next one.

</details>

<details>
<summary>Playing, the menus, going to an album or an artist</summary>

- **Playing**: a double click or `Enter` plays: an artist plays its tracks, an album its tracks, a track the whole table from it on.
- **Menus**: the right button opens a menu with **Play**, **Play next** (right after the track playing, also when shuffled), **Add to the playlist** and **Show in folder**, on an album also **Go to artist**, **Add to favourites** (or **Remove from favourites**), **Prepare the album…** (see [Preparing an album](#preparing-an-album)) and **Album info…** (the file info of all its tracks at once, where **Edit** edits their tags together), on a track also **Go to album**, **Go to artist**, **Rating**, **Edit tags…** and **File info…**.
- **Edit tags…** (`Ctrl+E`, also in the playlist's menu) opens the file info window with the tags of the selected files in text fields (see [File info](#file-info)).
- **Going to an album or an artist** chooses them in the panes, scrolls them into sight and selects the track the menu was opened on; a search or a view that would hide them is cleared. The keys `G` (album) and `Shift+G` (artist) do the same for the track selected in the tracks' table or the playlist, whichever was clicked last, else for the track playing.

</details>

### Views

**Views** narrow the library to the tracks that meet a set of rules, as Winamp's smart views did: the row under the artists names the view in use (**Whole library** at first) and opens the menu of the views, with **New view…** and **Edit…** for the one in use. The search, the panes and the status line work within the view; `Ctrl+1` shows the whole library, `Ctrl+2`…`Ctrl+9` the views in the order of the menu. The views are kept in the settings.

<details>
<summary>The rules and an example</summary>

- **A view** has a name, an icon (a note, a clapperboard, a lightning bolt, a heart, a star, a clock, a disc, a microphone, headphones, a globe or a folder), shown before its name in the accent or in a colour of its own, and rules, all of which must hold (or any one of them).
- **A rule** is a field (genre, artist, album artist, album, title, year, folder, format (one of several picked from a list: MP3, FLAC, M4A and the rest, by the extension; a CUE sheet's track by its image), bit rate, sample rate in kilohertz, length in minutes, days since the track came into the library, plays, days since the last play, rating, a cover in the tag), an operation (contains, is, starts with, is empty, less than, between, inside a folder…) and a value. Texts are compared without regard to case, and a text field's value and the sample rate have a menu of the values the library holds, so a genre is picked as the tags spell it and the files of an unusual sample rate are found with one rule.
- **The editor** says, while it is open, how many artists, albums and tracks the rules leave.
- **An example**: a view "Soundtracks" with the rule *genre contains soundtrack* and a view "Everything else" with *genre does not contain soundtrack* split the library in two; an artist with albums of both kinds is in both views, with the counts of each.

</details>

### Preparing an album

**Prepare the album…** in an album's menu, or **Prepare an album from a folder…** in the folders' menu (for an album not yet in the library), opens a window that is gone through from the top down: the preset in use, the album with its cover and fields, and **What will change**, a table with the values before and after. **In short** shows each change once with the number of files it is made in, the names of the folder and the files, the other files and the covers; **By file** shows every file with its own changes, and **Only the files that change** hides the others. What needs a look (a file that cannot be written, an empty field) is listed on top of the table. Nothing is written until **Apply**. An album of a CUE sheet is not prepared: its menu has no **Prepare the album…**, and a folder holding an image is declined. The choice of a folder starts where the previous album was chosen.

Once the album is prepared, the window shows it with its cover, what was done and the files by their new names. **Listen** plays it, **Move to the artist's folder** puts its folder into the artist's in the library (the report names that folder; an artist new to the library gets one beside the others'), and **Prepare another album…** goes on to the next. A move to another drive copies the files, checks them and only then deletes the old ones; a folder of the same name already there is never overwritten.

**Edit the presets…** opens the presets: their list (a new one is a copy of the one chosen) and the chosen one's settings in tabs. **Overview** tells in words what the preset does, with the main switches; **Details** beside each opens its tab. A change takes effect at once, and the line at the bottom says what the preset changes in this album; **Undo the changes** puts all the presets back as they were when the window was opened, and **Reset** gives the chosen one the standard settings. The first preset, **Standard**, prepares an album the way its first user does in Tag&Rename; another preset may do something else entirely.

- **Tags**: the track number written as Tag&Rename's "Format Track #" (as it is, `1`, `01`, `001`, `01` or `001` past 99 tracks, `01/16`) and the disc number (as it is, removed, only on an album of several discs, `1`, `1/2`); the track numbers from the tags (or the digits the file names start with), or in order where there are none, or all anew in order (by disc, then file name; each disc from 1); the album's title without the parts in brackets at its end naming an edition or a kind of release (`Album [Deluxe Edition]` and `Album (Acoustic Version) (EP)` become `Album`; the words are matched whole, with their endings), or without any part in brackets at its end; the year as four digits; the fields made alike in every file (album, album artist, year, genre: the value most files have) and the empty ones filled (the album artist from the artists, the title from the file's name, the artist from the album artist); the rest of the tag removed but for the parts chosen to stay (composer, comment, lyrics, ReplayGain, MusicBrainz, ratings, other pictures, people, release, music, encoder, links, sort orders, other; iTunes's own comments go with their kind: Sound Check with ReplayGain, the gapless data with the encoder, the CD's identifiers with other), and an MP3's ID3v1 and APE tags; old ID3v2 tags another program left in an MP3 after its own, which some players read; the fields every file must have, a file lacking one pointed out; the read-only attribute taken off a file to be written (on by default).
- **Genre**: the genre the artist's other albums in the library have, when there are any; the genres of one field parted at the letters given (`;,/|` by default), only the first ones kept (one by default: `Dark Synth, Shredwave, Synthwave` becomes `Dark Synth`) and written with the separator given; each spelt as the library spells it (`modern metal` becomes `Modern Metal`), those replaced in **Genres in order** with their replacements.
- **Cover**: the covers in the tags left alone, put in where there is none, replaced where they do not fit (their sides within a range of pixels and their size under a limit: by default 500 to 1500 pixels and 1000 KB; a cover the tags hold that fits becomes the album's) or replaced in every file; the album's cover taken from the folder (the cover's file, else a picture named as a cover) or from the tags first; its largest side in the tags; the cover's file in the folder, by a name of one's own (`folder.jpg` by default, `cover.jpg`, `front.jpg`, or made of the album's fields, `%album%.jpg`), left alone, given the picture the tags get, or the source picture as it is (always as a JPEG); it is never taken for an other file. The preparation's table shows the covers as pictures (larger in their tooltips), and **Choose…** beside the album's cover opens the pictures of the tags, the folder and its subfolders (scans, artwork): the one clicked is the album's cover this time, the preset's own is marked. **Find on the internet…** looks for the cover on iTunes and Deezer (see [Looking for a cover](#looking-for-a-cover)); the one taken is the album's cover this time and is written by **Apply**.
- **New names**: the files by a template (`%track% - %title%`; for an album of several artists `%track% - %artist% - %title%`) and the folder (`(%year%) %album%`), with the fields of the playlist's line, a menu of ready templates and of the fields to add, and an example from the album; spaces can become underscores. Characters are replaced in the names by a table, as in Tag&Rename (by default a colon is dropped, `/`, `\` and `|` become a hyphen, `"` an apostrophe, `?`, `*`, `<` and `>` are dropped); rows can be added, changed and removed, and a character Windows refuses that is left after them is dropped. A name another file has is not given.
- **From the names**: empty fields can be read from the files' names and the folder's by masks, as in Tag&Rename's "Get Tags from File Name": `%track% - %title%` for the files, `(%year%) %album%`, `%year% - %album%`, `%artist% - %year% - %album%` and others for the folder; `%skip%` passes over a part, and a backslash takes the folder above too (`%artist%\%year% - %album%`). Each file is read by the first mask that fits it. The folder fills only what no file's tag has. In the preparation's window the masks for one album can be the preset's, none, or typed; the table's tooltip tells which mask a value was read by.
- **The album's fields**: the window shows the album, its artist, year and genre most files will have; a value typed there goes into every file (it is shown in the accent colour, and the arrow beside it returns to what the preset makes). **Choose…** beside the genre offers the library's genres and leaving the files' genres as they are. A file or the folder keeps its name when a field the template needs (outside square brackets) is empty, so that no `() Album` is made of an album without a year.
- **Other files**: the folder's other files (scans, `.cue`, `.log`, `.nfo`, `Thumbs.db`…) kept, put into the recycle bin (on a local drive only: a network or removable one has none) or moved into a subfolder; a track's own lyrics, `.lrc` of its name, are not among them and are renamed with it. Under the album in the table, a list of the folder's other files the preset deletes or moves; a file unticked there stays where it is this time.
- **After applying**: the plays, ratings, loudness measurements and playlist entries follow the renamed files, a favourite album keeps its star, and the library is read again. What was done is kept in a journal, `prepare\<time>.json` next to the settings.

### Looking for a cover

**Find a cover…** in an album's menu opens a window that looks for the album's cover on iTunes and Deezer by the artist and the album of its tags. Both can be corrected in the fields on top; `Enter` or **Search** looks again.

- **The covers found** are shown with the album, the artist, the year (when the site gives it), the site and the picture's real size in pixels. The covers of the album itself come first, albums of like names under them.
- **Comparing**: a click chooses a cover, which is received in its full size and shown on the right under the one the album has now, each with its size, format and size in bytes. A double click, or a click on either of the two, shows it large. With both there, `←` `→` (or the switch under the picture) put one in the place of the other, at the same size, so that the difference is seen; the same keys open the comparison from the window.
- **Saving**: **Save** writes the cover into the tags of all the album's files, no larger than the side chosen beside (600 pixels by default, the same setting as in the [file info](#file-info)), into the folder's `folder.jpg` in its full size, or both, as ticked; the choice is kept. The tags' other fields and pictures stay as they are. For an album whose discs lie in folders of their own (`CD1`, `CD2`) the picture goes into the folder above them.
- **From the file info**: **Find a cover…** in the cover's menu opens the same window; the cover taken becomes the new cover there and is written by its **Save** with the other fields.
- **Albums without a cover…** in the folders' menu of the library bar opens the window with a list of the library's albums that have no cover, to go through them one after another. **Small** lists instead those whose cover is smaller than a chosen side (500 pixels by default); it is shown at once when every album has a cover. Each album gone to is looked for at once, and the first cover of the very album is chosen by itself; **Save** (or `Enter`) saves it and goes to the next album, **Pass over** goes on without saving, a click or `↑` `↓` go to any album of the list. Nothing is saved without **Save**.

### Statistics

The chart button in the library's bar (or `F6`) opens the library's statistics: how much music there is, over a wall of its covers, the plays and the time heard, and cards under them. The albums by year are piled up of their covers, one for each album; a switch lights up those heard. The tracks and artists played most are listed with their covers. From the log of the plays, which is kept since version 0.9.1, there are a calendar of the days with music, the album heard most in each month, the hours of the day and the days of the week the music plays at, and the period summed up: its plays, time, days with music and the album, artist and track heard most. They show the last twelve months; once the log has plays of more than one year, the arrows on the calendar choose a year. A shelf shows some of the albums not heard yet (a button on it shows others). The genres are a map, the larger the more tracks they have; the bit rates, formats, sample rates, track lengths, the library's growth, the last plays, the ratings and the tags follow. Every mark shows its numbers under the pointer; a click on an album, an artist or a track goes to it in the library. The cross, `Esc`, `Enter` or a click outside closes the window. The player and playlist layout, which shows no library, has no statistics either.

<details>
<summary>The charts</summary>

- **Bit rate**: the tracks by bit rate, from under 128 kbps to 320 and lossless files.
- **Formats**: the share of each kind of file, with its size.
- **Albums by year**: from the earliest year to the latest.
- **The library's growth**: the tracks in the library over the months, by when their files came into it (the files' time for a library's first reading).
- **Track lengths**: the tracks by length in minutes.
- **Genres**: a map of them by their tracks, those of one family (metal, rock, electronic and so on) together in one colour; a click shows the genre in the library.
- **Artists**: the ten with the most tracks.
- **Listening**: the share of the library played at least once, and the tracks played by how long ago they were last heard.
- **Ratings**: the tracks by their stars.
- **Played most**: the ten tracks and the ten artists heard most often.
- **Tags**: the share of tracks whose tags have a year, a genre, an album artist, a track number and a cover.
- **Sample rate**: the tracks by sample rate, and the numbers of stereo and mono ones.

</details>

### File info

A click on the cover in the player bar or a double click on the track's name there opens the file info window of the track playing; `I` (or `Alt+3`) and **File info…** in the context menus of the tracks and of the playlist open it for the track selected, `I` and **Album info…** in an album's menu for all the tracks of the album selected at once; with nothing selected, `I` shows the track playing. **Edit** in the window (or `Ctrl+E`) edits the tags. The cross, `Esc`, `Enter` or a click outside closes the window.

<details>
<summary>What the window shows</summary>

- **On top**: the cover (from the tag, else the album's folder) with the title, the artist, the album with its year, genre and the track's place (`track 1 of 11`, with the disc when the album has several), the rating and how many times and when the track was last played, the format, length, bit rate, sample rate, channels and size, and the buttons **Play** (the track is played where the playlist holds it, else the playlist is replaced by it), **Add to playlist**, **Edit**, **Spectrum** and **Folder** (shows the file in Explorer). When the library holds the album's other tracks, a click on the album shows all of them at once; a click on a star rates the track, and a click on the same star again removes the rating.
- **General**: the main fields of the tag (title, artist, album artist, album, composer, year, genre, track and disc numbers, comment) in a panel, two a line, each name with its value beside it, the disc with the track (`2 / 11 · disc 1 / 2`), an empty field dimmed and marked with a dash; a click on a value copies it; under it, in a panel of its own, **Additional**: the tag's other fields (publisher, copyright, BPM and the like), only those it has. For all the files at once, every field any of them has, with *(different)* where they differ.
- **Lyrics** in a tab of their own.
- **File**: the folder and the file name (a click copies either), the tags the file holds (for example `ID3v2.3 · ID3v1`), an MP3's encoder from its LAME tag (LAME with its settings restored from the tag, for instance `LAME 3.99r · -m j -V 4 -q 3 -lowpass 20.5`, or FFmpeg), the encoder delay and padding, the ReplayGain gain and peak of the track and the album, and the pictures in the tag with their sizes.
- **Spectrum**: the button under the audio properties (or `Shift+I`, also outside the window for the selected track) opens the spectrum of the whole track in a window of its own: the time across, the frequency from 0 Hz to half the sample rate upwards, the level in colour from black at −120 dB through blue, purple, red and yellow to white at 0 dB, with their scales. The file is decoded in the background, and the picture fills from the left; the pointer over it shows the time, the frequency and the level there. While the file is the track playing, a white line marks the current position and moves with it; the saved picture has no line. A lossy file shows where its encoder cut the highs (an MP3 of 320 kbps at about 20 kHz, of 128 kbps at about 16 kHz). Once the track is analysed, **Save as PNG…** (or `Ctrl+S`) saves the picture with its scales, the title and the facts as a PNG of 1800 × 1020 pixels. The window is resized at will and stays open after the file info closes; the cross or `Esc` closes it.

Their text can be selected and copied.

</details>

<details>
<summary>Editing the tags, several files at once</summary>

- **Edit** (or `Ctrl+E`) turns the main fields, the other fields the tag has and the lyrics into text fields; **+ Add a field** in the heading of **Additional** offers the usual fields the tag lacks (people, release, music, links), only those its format can hold (an ID3v2 tag written as 2.3 has no mood, release date or disc subtitle, FLAC's comments have no links), for all the files at once those every one of them can hold; the genre's field has a list beside it, the library's genres first and then about 130 usual ones (narrowed to those containing what was typed), so a genre is not spelled differently, and as it is typed in, the genres that fit are suggested under it (the arrows choose one, `Enter` or a click takes it, `Esc` hides them); the lyrics, of a single file, are folded under their heading (its arrow or title unfolds them, and they stay unfolded until the program is closed; folded, the heading counts their lines) and can be cleared, taken from a text file (**From a file…**: .txt or .lrc, UTF-8, UTF-16 or the ANSI code page) or from LRCLIB (**From LRCLIB**, by the artist, title and album typed in, synced lyrics with their times; while looking on the internet is on in the settings); with several files at once (an album) **Look on LRCLIB** under **Lyrics** finds each file's lyrics by its own tags, shows what came of each file in the list of files and writes them with the fields, leaving files whose tag has lyrics as they are, and the refresh sign beside the result asks LRCLIB again for the files it had nothing for or did not answer (with one file, it asks again past the answer kept); an ask that times out is made once more by itself; **Save** (or `Enter`) writes them (a file with the read-only attribute has it taken off for the writing and put back after; a file whose tag cannot be read whole, which writing would damage, is left as it is, and the message says so), **Cancel** (or `Esc`) gives them up, and while the fields are edited a click outside does not close the window. **Edit tags…** in the context menus of the tracks and of the playlist opens the window editing the selected files.
- **Several files** are shown one at a time, the arrows in the corner going from one to the next, or all at once (**« Album** from one of them, or **« All N** when they are not one album), as an album (**Album info…** in an album's menu opens it so): the album's title, its artist, the year, the genre, the number of tracks and their length, how many times they were played and the mean rating of those rated (`★ 4.2`) on top, the formats, bit rate, sample rate and size of all of them, and **Play**, **Add to playlist**, **Edit** and **Folder**; under them the tracks with their numbers and lengths (under headings of the discs when there are several, the artist after the title on a compilation, the track playing marked): a click shows that file, and the play sign in place of the number under the pointer plays the album from that track. Before the length each track has its rating in stars and, once any track of the list was played, a bar of how often it was played next to the album's most played track (the number of plays and the last one in the track's tip); the empty stars appear under the pointer, and a click on a star rates that track, on the same star again takes the rating away. Under the tracks **Shared tags** shows the tags every file has alike, and names the main fields the files differ in. Editing all the files at once, the main and the additional fields show the value the files share, or *(different)*, which is left as it is unless something is typed in, and under them the names of the files, a click on one showing that file. Going to another file writes nothing: while changes are not saved, the arrows, **« Album** and the names of the files are not available (else the changes would be lost or written into every file unasked); editing one of several files, **Save and back** and **Save and next** either side of **Save** write this file's changes (if any) and go on to edit the one beside it, and while LRCLIB is being asked neither going nor **Save** is available. The lyrics LRCLIB found for all the files neither hold going nor write anything: a click on a file opens it on the **Lyrics** tab with its lyrics in the field, as if typed in, to be checked, corrected and saved (or cancelled), and **Save and next** goes on to the next file with its own; the list of files marks those written and given up, and **Save** with **All N** writes the rest at once.
- **What is written**: only the fields typed in; an emptied field is removed, and several values of one field are separated by `; `. The rest of the tag (pictures, lyrics in other languages, other programs' frames) is kept; changed lyrics keep their language and description. MP3, FLAC, Ogg Vorbis, Opus, M4A, WAV, AIFF and APE are written; WMA, DSD, FLAC in Ogg and Matroska are not.
- **Files in use**: the track playing and the one after it are written too: the player lets go of the file for the moment of writing and goes on from the same sample, the sound going on from its buffer meanwhile. A file held by another program is named with the reason and the others are written. The library reads the files written again.

</details>

<details>
<summary>How an MP3's tags are written</summary>

Chosen in the settings window (Library, **Tags**):

- **The ID3v2 version**: by default the file's own, and 2.3, which every program and device reads, for a file without a tag; or the file's own and 2.4 for a new tag; or always 2.3 or 2.4.
- **ID3v1**, the short tag old players and car stereos read, read and written in the code page of Windows (Cyrillic as Windows-1251) or in one chosen in the settings (Windows-1251, 1252, 1250, DOS 866, KOI8-R), for files made on a Windows of another language; when it is changed, the library reads again the MP3s whose tags hold letters other than Latin ones; and **APE**, left by foobar2000 and MP3Gain: by default they get the same fields when the file has them, so they do not keep the old values; they can also be removed or left as they were, and ID3v1 can be written into every file.
- A file without an ID3v2 tag gets one holding what its APE and ID3v1 tags say.

</details>

<details>
<summary>Changing the cover</summary>

- **The cover large**: a click on the cover shows it large over the window, with its size in pixels, its format and its size in bytes; a click, `Esc` or `Enter` closes it.
- **The cover's menu**: the right button on the cover (or a click, when there is no cover) opens its menu with **Choose a picture…**, **Find a cover…** (see [Looking for a cover](#looking-for-a-cover)), the folder's picture (for example `cover.jpg`, when the folder has one) and **Remove the cover**; a JPEG or PNG file dropped on the window does the same. Outside editing, these start it.
- **Writing**: the new cover is shown at once and written with the fields by **Save**, as the front cover of the file shown or of all the files at once, in place of the cover the tag had; the tag's other pictures (a back cover, a booklet) are kept.
- **Size**: the same menu sets the largest side of a cover in the tag: as it is, 600 (the default), 1000 or 1500 pixels, or a size of one's own from 100 to 8192 typed in the field after them; a larger picture is made that large and written as JPEG, so that each track of an album does not carry megabytes of it. The choice is kept, and a new cover waiting to be saved is made again for it; under the title the window says the picture's size and the size it will be written at.
- **Save as folder.jpg** in the same menu writes the cover shown into the files' folder at once (**Replace folder.jpg** when the folder has one); the source priority in **Library → Covers** determines whether the library and player prefer the embedded or folder picture; tags have priority by default.

</details>

### Window and player bar

The window has two layouts (the settings window, Appearance, **Window**): with the library (the player bar, the library and the playlist beside it) and **Player and playlist**, as in the early Winamp; `Alt+L` switches between them. A click on the icon in the title row, or the right button on the row, opens the window's menu: the library and the playlist, ticked while shown, the mini player, keeping the window over the others, minimizing to the tray and the program only in the tray, the statistics, the settings, About and Exit, each with its key. In the default bar the player is on the left and a visualization on the right; the mouse wheel anywhere over the title row and the player bar changes the volume by the volume step (5 % by default).

<details>
<summary>The player bar</summary>

- **The player**: the time played in large digits (a click switches it to the time left, and back), the cover (a click opens the file info), the title, the artist and album, the bit rate, sample rate and channels (a double click on these lines opens the file info too); the seek bar with the length at its end; Previous, Play/Pause, Stop and Next; shuffle, repeat (off, the playlist, the track), the equalizer and the volume with a mute button.
- **The equalizer's button** is lit while the equalizer or the enhancer is on and opens them in a window of its own under the button (the same equalizer and enhancer as in the settings window; over them, a moving curve of how many decibels the two together add or take at each frequency at the moment, the pointer over it reading the values, a button beside the title hiding it; beside its cross, the limiter state, which a click switches), which the cross, `Esc` or the button close.
- **The compact bar**: the settings window offers a bar of one row instead: the buttons, the cover and the names, shuffle, repeat, the equalizer and the volume, with the seek bar and the times under them.

</details>

<details>
<summary>The player and playlist layout</summary>

A narrow window with a player of its own on top (a display with the time over the visualization, the track's number, artist, title and length in a field, the bit rate and the rest, the volume, the seek bar and the buttons) and the playlist under it, without the library, the status line and covers; the library is still read, for the names. A double click on the track's field opens the file info. The playlist button right of the equalizer (or `Alt+E`) folds the playlist away: the window becomes the player alone, as high as its bar, wider or narrower but not higher; the same button brings the playlist back at its height of before. Each layout, and the player alone, keeps its own size and place of the window. The settings, the file info and the equalizer open in windows of their own when the program's window is too small to hold them.

</details>

<details>
<summary>The taskbar, the tray, the media keys</summary>

- **Taskbar**: the program's button shows the position as its progress (yellow when paused) and has Previous, Play/Pause and Next under its thumbnail.
- **Tray**: with **Minimize to the tray** (the settings window, Player) an icon stays in the notification area: the window minimized leaves the taskbar for it, a click on the icon brings it back, and the icon's menu has Play/Pause, Stop, Previous, Next and Exit; its tooltip names the track playing. With **Only in the tray** the program has no taskbar button at all, shown or minimized, and the icon is always there. Both are also switched in the window's menu (the right button on the title row).
- **Track notices**: while the window is minimized (or in the tray), a small card by the notification area names each track as it starts for a few seconds: its place in the playlist, the title with its length, the artist, the album with its year and track number, and the cover. While the external input plays, the card names each track the other program goes on to, with "External input" in the place's stead and the cover the program tells (see [External input](#external-input)). The pointer over the card keeps it, a click brings the player's window back, the right button sends it away. It is not shown over a full-screen program or during a presentation. The settings window can also show it while the window is merely not active, turn it off, and set how long it stays.
- **Media keys** of keyboards, headsets and remotes control the player also while another window is active, and Windows' media panel by the volume shows the track; the settings window can limit them to the player's window or turn them off.
- **Volume keys** of keyboards and headsets can set the player's volume and mute it instead of the system's: always or only while the player's window is active (the settings window; off by default). A keyboard's volume knob (the wheel or the roller many keyboards have) works the same way: each notch it turns is a press of Volume up or down, so it turns the player's volume by the step, and pressing the knob, where it mutes, mutes the player. Bluetooth headphones that set the volume themselves stay the system's.
- **Over the other windows**: `Ctrl+T` keeps the window over the others; the pushpin is kept between runs.

</details>

### Visualizations

The display right of the player shows the sound heard. A click on it goes on to the next visualization (unless **A click switches the visualization** is off in the settings), and the right button lists them, with the colours' swatches under the list; the layout with the library and the player and playlist alone each keep their own visualization and its colours.

<details>
<summary>The visualizations and their colours</summary>

The scenes pick out drum hits by how quickly the bass rises above the surrounding music. A quiet passage can still set off a pulse, and a sustained bass note gives a single pulse. The harp, ripples, fireworks and liquid marble follow the start of each note in its own frequency band.

- The **spectrum analyzer** shows bars, LED segments or a smooth curve, with peaks that hold and fall. The bars are lit towards their tops, flash as their frequencies are struck and are mirrored in the floor, along which the beats run. The LEDs glow, go out with an afterglow and are mirrored in the floor too, and each beat sends a wave of light through the unlit part of the panel, and the curve glows as a neon tube with fading echoes behind it. The **mirrored spectrum** shows the left channel above the centre line and the right channel below it, with a seam of light between them that flares on the beats. A mono recording gives a symmetric display.
- **Ridges**. Recent spectra form a landscape like the cover of "Unknown Pleasures", in perspective, with slopes lit from one side. A sharp rise lights the crest in its frequency band and the highlight recedes with the ridge. The light of a beat runs over the crests to the horizon and flares in the sky there.
- **Strata**: a string per frequency band, the bass in front, held at a nut on the left and fanning out to the right, a translucent veil hanging from each; the layers wave together like silk, the loudness runs along them as bright swells, a note struck as a light, and the beats flare at the nut and pluck the strings.
- **Wings**: a pair of wings of light spread from a heart in the middle, a feather per frequency band, the bass along the leading edge. The loudness runs out along the feathers to the tips as bright swells, each wing following its own stereo channel. The wings open as the music grows louder, fold as it quietens and beat with a steady tempo; each beat flares the heart, runs along the feathers as a light and shakes sparks off them, and charges the heart, the louder the more: a ball of light grows in it and, once full, lets an aura go, a sphere of light growing through the wings.
- **Spectrogram**: the spectrum's history flowing left out of the spectrum heard now, a flame on the right with a line of its peaks; what stands out of the bands about it is brighter, so notes are glowing threads, the start of a sound has a bright edge, and the columns heard on a beat are brighter.
- **Synthwave** flies over a grid towards a striped sun between mountains raised by the spectrum. Each beat sends a wave of light along the grid from the horizon towards the viewer and flares the tail lights of a car driving ahead; palms line the road, a pair on each beat of the bar, the stars twinkle with the treble, and now and then one falls.
- **Hyperspace**: a flight through the stars that jumps to light speed. In open space the stars drift past nebulae, quicker with the loudness, each beat surging them. Once the music has been loud for a while the stars stretch, and on a beat the ship jumps into a tunnel of light, where each beat sends a ring along the walls; it drops out again after a while or when the music falls quiet. Quiet music stays among the stars. The bass lights what goes down, the treble what goes up.
- **Space battle**: a dogfight seen from a cockpit. Each new note sends a pair of laser bolts out of the middle past the viewer, in the colour of its frequency band, and a loud passage keeps up a crossfire far off. Each beat hits a fighter, and a clear one blows it up; once the tempo is found, the guns fire just before the beat, so the salvo lands on it. A strong beat also strikes the shield, which lights up in hexagons.
- **Star gate**: the corridor of light from the end of "2001: A Space Odyssey". The sound heard at each moment is a line of light on a slit in the middle, the bass at its centre, and the lines fly apart from it over two walls in perspective; each beat sends out a bright front and changes the colours behind it. The walls give way to planes above and below, a flight along a river between mountains in false colours that the sound raises on the horizon, an eye whose iris is the spectrum and a net of lozenges, and between them a black monolith comes up and swallows the view.
- **Lightning** strikes on the beats from a ball of plasma in the middle, which swells with the bass and flares with each strike. The channel it leaves breaks up into glowing beads, and small discharges run along it and along the edge it hit. Sharp accents in the middle and high frequencies trigger smaller bolts between beats, and a loud passage without either strikes now and then.
- **Vortex**: the waves heard flying out from the middle in swirling trails that fade, thrown outwards on the beats, as the pictures of Winamp's MilkDrop. Its scenes follow one another on the beats and blend into each other: the vortex itself, its arms wound out of an eye, the wave across, a tunnel of rings born on the beats, a butterfly of two mirrored vortices, rising smoke, a kaleidoscope, a starburst, a whirlpool and a corridor. The lights glow, and the beats fling sparks out ahead of the trails; the picture stays in the middle and flies forwards.
- **Fire**: flames rising from the spectrum over a bed of glowing coals, thrown higher on the beats, which send up fireballs that burst. Embers drift up with the smoke, and each note that starts cracks a coal and throws a spray of sparks.
- **Fireworks**: rockets go up as notes start in the bands (the bass on the left) and burst at the top of their climb; each beat bursts the rocket highest up as a large shell (a peony, a chrysanthemum, a willow, a ring, a ringed sphere, a crossette, a crackle or a palm) and lights the sky. The smoke drifts away in the light of the bursts, over the roofs of a town at night.
- **Disco**: a mirror ball over a dance floor lit from below. The floor's tiles are the spectrum, the bass on the left: each column is lit from the front row back as high as its part of the range is loud. The turning ball glints, throws rays into the haze and sends spots of light sliding over the wall and the floor. The lamps above light up with their frequencies, swing to a steady tempo and change their pattern every eight beats. Each beat flares the ball, runs over the floor as a wave of light and shakes glitter down. Now and then the coloured lamps go down and the ball shines alone.
- **Aurora**: folding curtains of light over a lake with snowy mountains, firs and a lit tent on its shore: green below, violet and rose above, made of fine rays that rise with the spectrum and fold faster as the music is louder; a note lights a shaft of rays at its pitch, and each beat makes the curtains flash and leap and sends a surge of light across. The lake shows it all, and now and then a star falls.
- **New Year's Eve**: a snowy glade at night, a village behind it, where the firs are the spectrum. Each small fir stands for its part of the range, the bass on the left: its garland is lit from the foot as high as that part is loud, and a note starting there lights the star on its top. The great fir in the middle, with a snowman and presents beside it, has the whole spectrum, the bass in the lowest turns of its garland. Each beat flares its star, shakes snow off the boughs and sends a wave of light both ways over the snow; with a steady tempo the firs sway to it. The louder the music, the faster the snow falls, and now and then a sleigh crosses the sky.
- **Spring garden**: boughs of a cherry at dawn, over a lawn with tulips and mountains far off. The flowers on each twig open as its part of the range is loud, the bass on the left, and a note starting there lights them. Each beat is a gust of wind from the left that bends the twigs and carries petals off; the louder the music, the thicker they fall, and now and then two swallows fly past.
- **Summer meadow**: tall grass, poppies, daisies, cornflowers and lupins under a noon sky, as tall as their parts of the range are loud, the bass on the left. A note sends a butterfly up from the flowers of its place; each beat runs over the grass as a wave of wind and carries dandelion seeds off. Now and then a balloon drifts over the hills.
- **Autumn grove**: maples and birches by still water at dusk. Each crown glows from below as high as its part of the range is loud, the bass on the left, and a note flares over it. Each beat bends the trees and carries leaves off, which whirl, lie down on the water with a ring and float; the water shows the grove upside down. Now and then a wedge of cranes passes.
- **Cloth**: a sheet of silk in perspective, its near edge hanging in folds: the spectrum pushes that edge, each beat drops a stone on it, a ring of light running out with the wave, and the treble rains on it; the waves reflect from the frame and pass through one another, the sheen slides over them and the sequins sewn on the silk flash.
- **Ripples**. A pond at night, the moon and the lights of paper lanterns in its water. Each new note drops a bead of water into it, and the rings break up the reflections as they pass. Bass sends wide rings across the left, treble sends small ones across the right. The lanterns glow with the spectrum and ride the waves. Of the drops starting together close to one another only the strongest falls, and the narrow player shows fewer drops. Each beat sends a large wave across the water.
- **Sound sand**. Grains on a glowing, vibrating plate trace symmetric patterns: Chladni figures, stars and rosettes. The chord sets the pattern, and louder music makes it finer. Each beat runs across the plate as a wave that tosses the grains up, a new pattern forming behind it. Treble makes the sand glint.
- **Liquid marble**. Paints flow and fold into one another as on marbled paper or in a poured acrylic, with thin pale veins and a gloss on the folds. The paint is carried along by a current, faster when the music is loud and surging on each beat; a note starting in a band sets an eddy turning at its place (the bass on the left), which winds the paint round and dies away. A beat also lets a drop fall into the bath: it opens, pushes the paint round it aside and is then carried off and drawn out with the rest. The colours play over the folds in bands of blue, violet and orchid that run slowly across them, and each beat pushes them on; the veins light up where their band plays. On a light theme the paints are pastels with white veins. The pattern is another one each time.
- **Ribbons**. Five satin ribbons, from the bass (rose, broad, in long waves) to the treble (azure, narrow, in close curls), wind across the display through and round one another. They show their face, their edge and their back, which is of another colour, and throw soft shadows on those behind. Where its band is loud a ribbon winds wider, is broader and shines brighter, and that runs along it from left to right; a beat sends a curl along every other ribbon (a bar's first beat along all of them) and shakes sparks off them.
- **Waveform**. The sound rolls in from the right as a turning body of light: the bass, the middle and the treble as layers of their own colours, one inside another, wound with glowing threads. A beat flashes and leaves a widening ring.
- **Oscilloscope**: the wave itself as a tube's green trace, held still on a tone: white hot where the beam turns, fine and faint where it leaps, with a bloom round it and an afterglow that fades behind it, over a graticule the beam lights as it passes. The beam flares on the beat; its height follows the loudness, so a quiet passage fills the screen too.
- **Goniometer**: a studio's panel for the stereo field. A round tube draws it with a glowing beam (a mono sound is a line straight up, a wide one a cloud); beside it needle instruments show the level of each channel, the balance of the channels and their correlation. The left channel is azure and the right rose. The level's 0 is the usual loudness of the music itself, so the needles move with a quiet track too. A narrow display keeps the levels alone.
- **Notes** heard in the music fly along a glowing treble and bass stave, each on its own line or space and in its own colour, a trail behind it for as long as it sounds. The names of the notes sounding stand at the right. The staves sway with the bass, beats run along them, and a steady tempo adds bar lines. On the **piano** the notes press the keys, light them and send beams of light up for as long as they sound. On the **guitar strings** each note is plucked at its own fret, its string swings and glows while it sounds, the note's name stands on the fret, and the beats light the guitar from inside.
- **Harp**. A lacquered harp with rose bass strings, violet middle ones and azure treble ones. A note plucks its string: the string blurs as it vibrates and shines in the lacquer of the soundbox, two glints travel from the point of the pluck to its ends, and motes of light rise from it. The long bass strings on the left vibrate more slowly and ring longer. Each beat sends a wave of light along the soundbox from left to right.
- **No visualization** shows the program's name in the display (in the narrow player of the player and playlist layout, nothing). The key of **Visualization on / off** (none by default, the Keys page of the settings window) turns the visualization off this way and brings the last one back.
- **Colours** are chosen apart from the theme, and the display stays dark in the light themes too: each visualization's own colours, chosen for it (the default: dusk for the spectrum, from rose through violet to blue across the frequencies, northern lights for the mirrored spectrum, from a light seam on the middle line through indigo and teal to mint, neon from coral through violet and blue to mint for the curve, turquoise through mint to fresh green for the ridges, azure through violet to rose for the wings, a deck's azure with a red top for the LEDs, midnight blue through violet and rose to near white by the level for the spectrogram, Outrun's sun and grid for synthwave, green phosphor for the oscilloscope, a colour wheel for the notes and so on), the accent's shades, a rainbow across the frequencies, green to red by the level as in Winamp, fire, the colours of the cover of the track playing (up to three, across the frequencies, changing smoothly with the track; the accent's shades for a track without a cover), or a scheme of one's own: three colours (the low, the middle and the high) and a light for the peaks and sparks, worked out from them unless chosen. Each visualization lays the scheme out as its own colours lie: across the frequencies, by the loudness (the LEDs, the spectrogram, the fire, the oscilloscope), symmetrically (synthwave, the lightning) or round a closed ring (the notes). The scheme's swatch, last in the display's menu, opens a panel with its colours under the display, so each change is seen at once; the colours can also be taken from the visualization's own, the cover's or the accent's.

</details>

### Mini player

The button left of the window's own in the title row (or `Ctrl+M`) switches to the mini player: a small square window, always over the others, showing the cover of the track playing (the program's icon when there is none). A double click on it, `Esc` or `Ctrl+M` bring the whole window back at its size and place.

<details>
<summary>The names, the controls, the record, the window</summary>

- **Names**: the title and the artist are shown centred along its top (a line too long for the window, even in a smaller font, runs to its end and back, as Winamp's title did), on a band fading into the cover; a click on the cover hides them, leaving the picture alone, and another shows them again.
- **Controls**: while the pointer moves over it, a button back to the whole window appears at the top right, and the seek bar, Previous, Play/Pause, Next and the volume along its bottom, as many as its width holds (down to Play/Pause alone in the smallest window, 120 points; the wheel still sets the volume).
- **The cover or a record**: the right button's menu on the cover switches the names and chooses how the cover is shown: **Cover**, the square; **Record**, the cover as the label of a vinyl record that turns while the music plays, gathering speed and running down as it starts and stops; **Record, closer**, the same with a larger label and a narrower band of grooves.
- **The record** is round, with a soft shadow, and what lies round it and in its spindle hole is seen through the window (clicks there go to the windows behind); the title is on the vinyl over the label, the artist under it, the position a ring along its edge, and under the pointer Play/Pause appears in its middle, the way back to the whole window under it and, in a larger window, Previous and Next beside it.
- **The window**: the cover moves it, and it is drawn to the edges of the screen as it comes near them; its edges size it (it stays square). It first appears in the bottom right corner of the screen and afterwards where it was left; the mini player is kept between runs.

</details>

### Playback

Media Foundation, the media framework of Windows, decodes the files, and the WASAPI shared mode plays them on the default device or the one chosen in the settings; a change of the default device or a device unplugged is followed without stopping. The track after the current one is opened in advance, so tracks of one format follow each other without a pause. An MP3 or AAC encoder adds silence before the music and after it; MetalAMP reads how much from the file (an MP3's LAME tag, an M4A's iTunes tag `iTunSMPB` or edit list) and leaves it out, so an album recorded without pauses plays as one piece. A pause, a stop, a seek and a switch to another track fade the sound out over 30 milliseconds after what the device already holds (about 0.15 seconds), and a resume or a seek fades it back in, so the wave is not cut with a click.

### External input

MetalAMP can also play what another program plays, such as a streaming service's app or a browser, through its sound processing (the equalizer, the enhancer, the limiter) and visualizations, as Winamp did with a line-in plugin. This takes a virtual audio cable: a pair of devices that Windows sees as a speaker and a microphone, where what plays into the one comes out of the other. The free [VB-Audio Virtual Cable](https://vb-audio.com/Cable/) does it; once it is installed (it asks for a restart), the devices **CABLE Input** (a speaker) and **CABLE Output** (a microphone) appear. Then:

1. In Windows' sound settings, **App volume and device preferences** (Windows 10) or **Volume mixer** (Windows 11), the other program's output is set to the cable's input, **CABLE Input**. The program must be playing to be listed there. Its sound is no longer heard directly: it goes into the cable. Other programs and the system's own sounds stay on the speakers.
2. In MetalAMP's settings, on the **Sound** page, **External input** is set to the cable's other end, **CABLE Output**. The output device stays the real speakers or headphones (or Windows' default, when that is not the cable): MetalAMP refuses to play into the cable's input, its own input, and says so.
3. The **L** key, or **External input** in the window's menu (the right button on the title row), starts the external input; the same key stops it, and so does Stop or playing a track of the playlist.

To give the program its own sound back, its output is set back to **Default** in the same Windows settings.

While the external input plays, the player shows the title, the artist and the cover of what the other program plays, when the program tells Windows (as Yandex Music, Spotify and the browsers do: what the volume flyout shows), else "External input" and the device; a click on the cover in the player bar shows it large over the window (a click, `Esc` or `Enter` closes it). When the program tells where in the track it is (Yandex Music does), the time and the seek bar follow the track, with its length; else the time counts from the start of the external input and a short piece wanders slowly to and fro along the seek bar. Previous, Next and Pause (the buttons, the keys, the tray, the taskbar) go to the program, and the seek bar, the seek keys and a synced line of the lyrics seek in its track, as far as it takes them (Yandex Music takes all of them); a pause or a play in the program's own window is followed, and stopping the external input, or closing MetalAMP while it plays, pauses the program. Both are on the **Sound** page (**Control the program**, **Seek in the program**); switched off, the buttons act on MetalAMP alone. The lyrics are looked up in LRCLIB by the artist and the title the program tells (when looking online is allowed); synced ones follow the program's track when it tells where it is, else they are shown as plain text. The first time, an antivirus may ask whether MetalAMP may record from the cable: until it is allowed nothing is heard, and the player says that it waits. The sound is heard about 0.1 seconds after the other program plays it. The cable and the sound card run on clocks of their own, which differ slightly; MetalAMP plays a little faster or slower (by at most 0.3 %, inaudibly) to keep the delay even over hours, instead of dropping or repeating sound.

### Sound processing

The sound can be processed on its way to the device, all of it off by default and switched on in the settings window (Sound). The spectrum analyzer shows the result.

<details>
<summary>Loudness, balance and mono, equalizer, enhancer, crossfade, limiter</summary>

- **The same loudness for every track** measures a track after EBU R128 in the background before its first play (the measurement is kept, so each track is read once) and brings it to −18 LUFS, a quiet track only as far as its peaks allow.
- **Balance and mono**: the balance turns one side down (towards the left, the right channel is quieter, and the other way); mono gives both channels the same sound, the two mixed, for one earphone or speakers far apart. Both change smoothly and need no limiter.
- **Equalizer**: ten bands, an octave each, from 31 Hz to 16 kHz (the first raises everything under it too, the last everything over it), and a preamp, with neighbouring filters compensated so their boosts do not pile up. It works after the enhancer, so its sliders are heard whole with the enhancer on. Changes fade over 50 milliseconds; Flat with a zero preamp preserves the original samples. Twelve moderate presets (Warm, Bright, Bass, Vocal, Rock, Metal, Pop and others) use a neutral 0 dB preamp. Preamp gain is adjusted manually; the limiter catches peaks when enabled. The line shows the combined response of the bands and preamp at 48 kHz. Custom curves can be saved under a name with their chosen preamp.
- **Enhancer**: a multiband automatic gain control modelled on recordings of a well-known enhancer, with its controls. Six detectors follow how the energy of the sound is spread across the spectrum and raise each region as far as it is quiet, with one gain for both stereo channels and no change of phase. **Drive** (0 to 140 %) sets how much of everything below is applied; at 0 only the levels remain. **Fidelity** and **Ambience** (0 to 10) raise quiet sound further, less the louder it is: Fidelity across the range, Ambience mostly from 160 Hz to 10 kHz and a little unevenly across it; together they raise less than the sum of each. **Bass type** goes from Deep (the low bass raised far more, the quieter it is) to Punch (the low middle, 250 Hz to 1 kHz, raised instead); **Treble type** from Sharp (5 to 12 kHz raised) to Smooth (the whole top from 1.6 kHz raised and the middle a little lower). **Bass**, **Mid** and **Treble** (±6 dB) are a fixed equalizer after the rest. The **Loud** preset, the default (Drive 135 %, Punch 30, Smooth 50, Bass +2.0 dB, Treble +1.8 dB, Fidelity 5.5, Ambience 7.0), is the one the model was fitted at. A list beside the switch holds the presets: Neutral (Drive 100 % with everything else at its middle), Loud, then the others (Acoustic, Classical, Electronic, Jazz, New Age, Pop, Reggae, Rock), and one's own, saved with the plus and deleted with the bin as the equalizer's; it names the preset the controls stand at, or "Custom". A control whose value differs from the preset's shows it in the accent, and a double click on it puts the preset's value back. Changes glide over about 25 milliseconds. Hiss in a pause, under about −60 dBFS, is not raised. The enhancer leaves room for its peaks. How it works, how it was measured and fitted, and how close it comes to the original are described in [docs/enhancer.md](docs/enhancer.md).
- **Crossfade** (up to 12 seconds, off by default) fades the end of a track into the start of the next; between the tracks of one folder it is left out unless asked for, so an album still plays without gaps. A track chosen while another plays (Next, Previous, a double click) can fade in as the other fades out, up to 5 seconds (off by default: the other fades out over 30 milliseconds). A seek can likewise crossfade from the place left into the one sought over 0.3 seconds (off by default: the one fades out and the other in).
- **Comparison**: the Unprocessed button of the sound tuning window plays the sound without the equalizer and the enhancer at the same loudness as with them, so that what they change is heard rather than how loud it is. Another click, a change of the settings or closing the window brings the processing back.
- **Limiter**: whenever any of these is on, a look-ahead limiter after them keeps the sound from clipping, using 4× inter-sample peak detection and signal-dependent recovery to hold peaks near −1 dBTP as heard, after the player's volume: the lower the volume, the more room the sound has before the limiter, and at 80 % or less the equalizer's presets hardly reach it; a raised preamp then makes a loud track denser rather than louder. How much it holds back at the moment is shown beside its state in the sound tuning window. The limiter can be turned off: raised bands and preamp are then heard as raised, what goes past full scale is clipped (as the sound is handed to Windows, whose own audio engine would instead turn the whole sound down for up to half a second after such a peak), and loudness normalisation raises a quiet track only up to full scale. While the enhancer is on, the limiter has a switch of its own, on by default as well; at a volume of 80 % or less it hardly ever works then.

Processing keeps a fixed delay of about 29 milliseconds at 44.1 kHz (27 milliseconds at 48 kHz), including with the effects off, so switches do not insert silence or skip samples. With all effects off, the delayed samples retain their original values. The end of the delay is played before playback finishes.

</details>

### The playlist

The playlist on the right (`Alt+E` shows or hides it) lists "Artist – Title" with the length of each entry and the total at the bottom; its search field narrows the list (by the line, the artist, the title and the album). A double click or `Enter` plays an entry. Files and folders dropped on the window are added to the end of the playlist, a folder as the audio files in it and in its subfolders, in the order Explorer shows them (and played if nothing plays); `Ctrl+O` opens files instead of it. The playlist is kept between runs.

<details>
<summary>The line, dragging, the menu, the cover, the lyrics</summary>

- **The line** is set on the Player page of the settings: ready forms (title alone, title – artist, with the album or the year) or a template of one's own with the fields `%artist%`, `%title%`, `%album%`, `%albumartist%`, `%year%`, `%track%`, `%disc%`, `%genre%` and `%filename%`, where a part in square brackets is shown only when a field in it has something (`[%artist% – ]%title%`, the default); the numbers and the lengths can be hidden.
- **Dragging**: tracks (the selection) and albums (from the table or the covers) are dragged from the library into the playlist, to the place a line shows. Entries are selected with `Ctrl` and `Shift`, dragged to another place, removed with `Delete`.
- **A mix** is a playlist the program picks and goes on adding to while it plays: the button under the genres or the years in the library's left column (or **Mix** in the menu there, in the artists' menu too) plays one of the family, the genre, the years or the artist chosen, of the favourites or of the whole library; **Mix of this genre** in the menu of a track, an album or a playlist entry plays one of its genre, from the track itself (the track playing plays on). Tracks rated high, of favourite albums and played before come oftener, those heard in the last days seldom, those of one star never; every fourth one is a track not heard yet. An artist does not come again before four tracks of others (in a mix of one artist their albums take turns), and tracks under a minute are left out. The row over the list names the mix; its cross stops the adding, the list stays. A mix goes on after a restart.
- **Back**: `Ctrl+Z` (also in the right button's menu, and a button in an emptied playlist) brings the playlist back as it was before the last change: cleared, replaced by an album played, entries added, removed or moved; up to twenty changes, until the program is closed. A track still playing goes on; when the list brought back does not hold it, the track heard then goes on from where it was.
- **The menu**: the right button's menu also has **Play next** (the entries moved right after the one playing), **Go to album** and **Go to artist**, which show an entry's album or artist in the library, and **Rating**.
- **Under the list** a panel shows the lyrics of the track playing when it has any, else its cover (as large as the panel allows; a click on it opens the file info). The picture button in the playlist's bar shows or hides the panel; a round button in its top right corner, which appears under the pointer, switches it to the other one (the lyrics over the cover, the cover over the lyrics), and its right button chooses among **Lyrics if there are any, else the cover** (the default), the cover and the lyrics.
- **The lyrics** of the track playing take the cover's place under the list (in the player and playlist layout the microphone's button opens them in a window of their own, which keeps its size and place; the player's keys work in it too; **Open in a window** in their menu moves them there from under the playlist, and **Show under the playlist** in the window's menu brings them back): from an `.lrc` file of the track's name beside it, else from its tag, else (unless turned off on the Library page of the settings, **Lyrics**) from [LRCLIB](https://lrclib.net), an open database of lyrics, which is sent the artist, the title, the album and the length; what it answers is kept in the `lyrics` folder next to the settings. **Source priority** in the same section shows LRCLIB's lyrics before the file's own instead (the file's when LRCLIB has none). Synced lyrics light the line sung and keep it in sight, a click on a line goes to it, and the mouse wheel scrolls them by hand. The right button chooses what the panel shows, copies the lyrics or asks LRCLIB again; over lyrics of the tag or an `.lrc` file it offers **Show LRCLIB's lyrics**, which are then shown for that track from then on, until **Back to the tag's lyrics** (the file itself is not changed); such a choice for a track goes before the priority. Over LRCLIB's lyrics **Save into the tag** writes them into the file's tag, synced ones with their times (LRC), as the file info writes tags, so the file has them without the internet.

</details>

<details>
<summary>Kept between runs, saved playlists, M3U files</summary>

- **Between runs**: the playlist is kept as `playlist.m3u8`, with the track playing and the place in it: the first Play after a start takes up from there (another track chosen starts from its beginning; a track stopped starts over).
- **M3U and M3U8** playlists open as their entries.
- **Saving**: the button under **Playlists** in the library's left column saves the list under a name or to a file of one's choice. Saved playlists are M3U8 files in the `playlists` folder next to the settings, so other players open them too.
- **Without the library** (the player and playlist layout, or no music folder yet), the playlists button in the playlist's bar does the same, and its menu lists the playlists saved and the M3U and M3U8 playlists found in the library's folders, each with its number of tracks: a click opens one in place of the list and plays it, the cross puts a saved one into the recycle bin; one of the library's folders, marked M3U or M3U8, is only taken out of the list, its file staying, and the menu puts those taken out back.

</details>

### Settings

The settings window (`F5`, or `Ctrl+P`, or the gear in the library's bar) lists its pages on the left: **Appearance**, **Visualization**, **Player**, **Library**, **Sound**, **Keyboard shortcuts** and **Updates**. **Reset the page** puts the settings of the page shown back to their defaults; until something else is changed or the window is closed, **Undo the reset** in its place brings them back.

<details>
<summary>Appearance</summary>

- **Interface**: the language; the layout of the window and of the player bar (see [Window and player bar](#window-and-player-bar)).
- **Colours**: the theme (fifteen dark ones, among them dusk, plum, forest green, espresso and rose with a cast of their colour, the four seasons (winter, a violet night with the pink of a garland's lamps; spring, a blue sky with pink blossom; summer, a green meadow under a blue sky; autumn, orange leaves) and sakura, pink with the green of young leaves, and three light ones, sepia, lavender and white); the colour of the controls (the theme's own, the default, which changes with the theme, each theme having a colour that suits it, amber in the dark one; nine ready ones; or one's own, picked or typed as HEX, RGB or HSL); the colours of the selection and of the track playing (each from the colour of the controls, grey, slate, blue, teal, purple or one's own; the track playing also the brightest, white on a dark theme).

</details>

<details>
<summary>Visualization</summary>

- **Display**: the visualization and whether a click goes on to the next one (see [Visualizations](#visualizations)).
- **Colours**: the visualization's colours, or one's own scheme.

</details>

<details>
<summary>Player</summary>

- **Playback**: the seek step (5 seconds by default, 1–60 s) and the volume step (5 % by default, 1–25 %).
- **Playlist**: the line of an entry, the numbers and the lengths (see [The playlist](#the-playlist)).
- **Media keys**: always, in the player's window only, or off; **Volume keys**: the player's always, in its window only, or never (the default), and their own step (2 % by default, 1–25 %; a volume knob sends a press a notch).
- **Tray**: **Minimize to the tray**, **Only in the tray**.
- **Track notices**: while the window is minimized (the default), while it is not active, or never; how long a notice stays (4 seconds by default, 1–15 s).

</details>

<details>
<summary>Library</summary>

- **Folders**: the folders of music, added and removed here as well as in the folders' menu of the library's bar (**Reset the page** leaves them alone).
- **Covers**: **Source priority**, tags first (the default) or folder first, applied to the library and player without restarting; a missing or unreadable picture falls back to the other source. The tag editor always shows the embedded picture first.
- **Lyrics**: the search on the internet and which lyrics go first (see [The playlist](#the-playlist)).
- **Tags**: how an MP3's tags are written (see [File info](#file-info)).

</details>

<details>
<summary>Sound</summary>

- **Output device**: Windows' default, which follows the device chosen in Windows, or one of the devices present; a chosen device that is absent when a track starts is replaced by the default one until it is back.
- **External input**: the recording device the external input plays, and whether the player's buttons (**Control the program**) and seeking (**Seek in the program**) go to the program playing into it (see [External input](#external-input)).
- **Loudness** (normalisation and the limiter), **Channels** (balance and mono), **Between tracks** (crossfade), **Equalizer** and **Enhancer** (see [Sound processing](#sound-processing)).

</details>

<details>
<summary>Keyboard shortcuts and Updates</summary>

- **Keyboard shortcuts**: see [Changing the keys](#keyboard-shortcuts).
- **Updates**: the update check (see [Update check and privacy](#update-check-and-privacy)).

</details>

## Keyboard shortcuts

The keys below are the defaults; those of the player's actions can be changed in the settings window (**Keyboard shortcuts**), and the tooltips show the keys in use. The keys of the lists (the arrows, `Enter`, `Delete`), the arrows over the player bar and the letters over the artists stay as they are.

<details open>
<summary>Playback and sound</summary>

| Key | Action |
|---|---|
| `Space`, `C` | Play / pause |
| `X` | Play |
| `V` | Stop |
| `Shift+V` | Stop after the current track (again: go on as usual); the Stop button is lit meanwhile, and the playlist's menu has it too |
| `Ctrl+Right`, `B` | Next track |
| `Ctrl+Left`, `Z` | Previous track (the start of the current one after its first 3 seconds) |
| `Shift+Right` / `Shift+Left`, or `Right` / `Left` with the pointer over the player bar | Forward / back by the seek step (5 seconds by default; **Seek step** in the settings window, Player, 1–60 s) |
| `Ctrl+Up` / `Ctrl+Down`, or `Up` / `Down` with the pointer over the player bar | Volume up / down by the volume step (5 % by default; **Volume step** in the settings window, Player, 1–25 %) |
| `M` | Mute |
| `R` | Repeat: off, the playlist, the track |
| `S` | Shuffle |
| `L` | External input on / off |
| Media keys | Play/Pause, Stop, Previous and Next of a keyboard, a headset or a remote, also while another window is active; the settings window can limit them to the player's window or turn them off |
| Volume keys | Volume up, down and mute of a keyboard or a headset (a volume knob too) set the player's volume (by their own step) instead of the system's, when the settings window says so: always or in the player's window only |

</details>

<details>
<summary>Library and playlist</summary>

| Key | Action |
|---|---|
| `Ctrl+F` | Search the library |
| `Ctrl+1` … `Ctrl+9` | The whole library (`1`) or one of its views, in the order of the views' menu |
| `Ctrl+O` | Open files |
| `Ctrl+Shift+O` | Add a music folder |
| `Ctrl+Z` | The playlist as it was before the last change |
| `Ctrl+R` | Show the selected file in Explorer (else the one playing) |
| `Alt+E` | Show or hide the playlist |
| `I`, `Alt+3` | Info on the selected album or track (else on the track playing) |
| `Shift+I` | Spectrum of the selected track (else of the one playing; in the file info, of the file shown) |
| `Ctrl+E` | Edit the tags of the selected tracks (in the playlist when it was clicked last); in the albums' pane, of every track of the album chosen, in the artists' pane, of the artist chosen |
| `G`, `Shift+G` | Go to the album, to the artist of the selected track (else of the one playing) |
| Arrows, `Page Up`, `Page Down`, `Home`, `End` | Move in the pane clicked last |
| Letters, with the pointer over the artists | Go to the first artist starting with them (the same letter again goes on to the next one) |
| `Enter` | Play the selection |
| `Esc` | Clear the selection: of the tracks first, then of the album (in the playlist when it was clicked last) |
| `Delete` | Remove from the playlist |
| `Ctrl` + wheel over the covers | Larger or smaller covers (also the right button on the covers' button in the library bar: four sizes and a slider) |

</details>

<details>
<summary>Window and program</summary>

| Key | Action |
|---|---|
| `Alt+L` | The library shown, or the player and playlist alone (also the title row's menu) |
| `Ctrl+M` | Mini player: the cover with the least of the controls, over the other windows (again, or `Esc`: the whole window back); also the button left of the window's buttons |
| `Ctrl+T` | Keep the window over the other windows (again: no longer) |
| `F1` | About |
| `F6` | Library statistics (also the chart button in the library's bar) |
| `F5`, `Ctrl+P` | Settings (also the gear in the library's bar) |

</details>

<details>
<summary>Changing the keys</summary>

On the **Keyboard shortcuts** page of the settings window each action of the player is listed with its keys:

- A click on a key waits for another to take its place, **+** adds one more (a side button of the mouse too), the cross removes one.
- A key another action had is taken from it, which the page says, with **Undo**.
- The round arrow gives an action its default keys back, and **Reset the keys** puts them all back.
- The search field finds an action by its name or its key.

</details>

## Update check and privacy

The update check is optional. The installer offers it as a task, selected for a first installation; the portable copy has it off by default; **Check at start-up** on the Updates page of the settings window turns it on or off at any time. When it is on, the program asks the GitHub Releases API (`api.github.com`) for the latest release at most once a day; **Check now** in the same window asks at once. The request carries nothing but the program version in its `User-Agent` header, and nothing is downloaded at this stage. When a newer release exists, a button with its version appears in the title row; its menu opens the release page in the browser and, in an installed copy, installs the update (also offered on the Updates page): the installer is downloaded from the release into the temporary folder, its size and SHA-256 are checked against the release, then the program closes, the installer runs with its progress window only, keeping the choices of the previous installation, and the program starts again. A portable copy offers the release page only.

Lyrics a file lacks are looked for on LRCLIB (`lrclib.net`) by the track's artist, title, album and length, while this is on in the settings. A cover is looked for only by **Find a cover…** and **Find on the internet…** (in the album's preparation), and for the albums gone to in **Albums without a cover…**: the artist and the album are sent to iTunes (`itunes.apple.com`) and Deezer (`api.deezer.com`), and the pictures are received from their servers. Otherwise the program does not access the network.

## Building

Requirements: Windows 10 or later, a stable Rust toolchain (MSVC target, 2024 edition) and the Visual Studio 2022 Build Tools with the C++ workload. For `build.py`, [uv](https://docs.astral.sh/uv/).

```
uv run build.py          # target\release\metalamp.exe
cargo test
```

<details>
<summary>How the build works, the built-in measurements</summary>

`build.py` first closes a `metalamp.exe` running from the project's `target` folder, because it would lock the file, then runs `cargo build --release`. When the program is not running, plain `cargo build --release` works as well. The executable links the C runtime statically (`.cargo/config.toml`), so it needs nothing beyond Windows itself.

Three measurements are built in: `metalamp --bench scan <folder>` reads a folder as a first scan does and prints the times, `metalamp --bench gapless <file.mp3>` compares what the decoder gives with the file's LAME tag, and `metalamp --bench loudness <file>` measures the file's loudness (EBU R128), its peak and the gain of normalisation.

</details>

## Installer and release

The release script builds the executable, the installer and the portable archive. It needs [Inno Setup 6](https://jrsoftware.org/isinfo.php).

```
python tools/make_release.py              # tests, release build, installer, archive
python tools/make_release.py --no-tests   # the same without cargo test
python tools/make_release.py --install    # then a silent installation over the installed copy
```

<details>
<summary>The release procedure</summary>

The script writes the files to `dist` and takes the version from `Cargo.toml`. The installer script is `tools/setup.iss`; `metalamp.exe --export-icon <file.ico>` writes the installer icon, and `metalamp.exe --register` / `--unregister` register the file types for the current user, `--updates on` / `--updates off` turn the update check at start-up on or off (the installer runs them).

Releases on GitHub are built by the **Release** workflow (`.github/workflows/release.yml`). After the version in `Cargo.toml` is updated and committed, pushing a matching tag publishes a release with the installer and the portable archive:

```
git tag v0.1.0
git push origin v0.1.0
```

The workflow stops if the tag does not match the version in `Cargo.toml`. Running the workflow manually (Actions → Release → Run workflow) builds the files and attaches them to the run, without making a release.

</details>

## Built with

MetalAMP is built on the following open-source projects:

- [egui / eframe](https://github.com/emilk/egui): the user interface and the window;
- [lofty](https://github.com/Serial-ATA/lofty-rs): reading tags and audio properties;
- [Symphonia](https://github.com/pdeljanov/Symphonia): decoding FLAC, Ogg Vorbis and AIFF, reading Matroska;
- [symphonia-opus](https://github.com/jiztastamablastamarang/symphonia-opus): decoding Opus;
- [dst-decoder](https://github.com/bleggett/dst-decoder): decoding DST (compressed DSD), a port of the MPEG-4 reference decoder;
- [ape-decoder](https://github.com/OMBS-IO/ape-decoder): decoding Monkey's Audio (APE);
- [image](https://github.com/image-rs/image): decoding covers and writing their thumbnails;
- [walkdir](https://github.com/BurntSushi/walkdir) and [rayon](https://github.com/rayon-rs/rayon): walking the folders and reading tags in parallel;
- [serde](https://serde.rs) and [serde_json](https://github.com/serde-rs/json): the settings and the library index;
- [windows-rs](https://github.com/microsoft/windows-rs): Media Foundation, WASAPI and the Win32 API;
- [rfd](https://github.com/PolyMeilex/rfd): the file and folder dialogs;
- [Inno Setup](https://jrsoftware.org/isinfo.php): the installer.

## License

MIT, see [LICENSE](LICENSE). The libraries compiled into the program and the fonts of its interface keep their own licences: [licenses/THIRD_PARTY_NOTICES.txt](licenses/THIRD_PARTY_NOTICES.txt), also shown by **Third-party licenses…** in the About window (with a search, Ctrl+F) and shipped with the installer and the portable archive.
