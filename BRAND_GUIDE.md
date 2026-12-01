# Brand guide

Status: working design direction, reviewed 2026-11-30. The design tokens in
`src/styles/tokens.css` remain the implementation source of truth.

## Product promise

Switch SD Manager makes it clear what is on a Switch memory card and in the
person's game folders, then helps them add games, find missing updates and
extra content, and care for the card with a preview before local changes and a
check afterwards.

The product should feel like a dependable desktop utility: considered,
composed and calm. Confidence comes from clear state and useful artwork, not
from decorative panels, gradients, badges or long explanations.

## Personality and voice

- **Direct:** use familiar words and short sentences.
- **Careful:** say what will change, where it will change, and what remains
  safe.
- **Capable:** keep technical facts available under Details without putting
  them in the main path.
- **Quiet:** give each screen one clear primary action and keep secondary
  controls close to the content they affect.

Prefer short labels such as **On your card**, **In your folders**, **Update
ready**, **Extra content ready**, **Add to card**, and **Check this card**.
Avoid paragraphs that repeat the visible state. For an error, use three short
parts: what happened, what is still safe, and what to do next.

FTP setup should fit in one brief instruction, an address field and **Connect**.
Keep the unencrypted-connection note to one sentence. At the file action, name
the exact item and say that overwrite or delete happens immediately and is not
part of card undo.

## Visual direction

### Color and surfaces

Use the semantic tokens in `src/styles/tokens.css` in both themes:

| Role | Direction |
| --- | --- |
| Page and sidebar | Warm, quiet neutral surfaces |
| Main action and focus | Blue accent with a visible focus ring |
| Good, caution and danger | Green, amber and red only for their matching state |
| Borders | Fine separators that structure lists without boxing every item |
| Artwork background | Neutral contrast that lets real cover art read clearly |

Color never carries meaning by itself. Status always has a word or icon as
well. Do not add one-off colors or shadows in components; change the tokens and
the guide together when the palette changes.

### Type, spacing and shape

The current system UI font, 4 px spacing scale, 4/6/8 px radii, and 120/180 ms
motion tokens are the baseline. Use a compact page title, clear section labels,
and readable body text. Keep labels and metadata secondary to the game name,
status and next action. Respect text scaling and reduced motion.

Use elevation for a real overlay or focused detail surface. Do not stack cards
inside cards to create hierarchy; use headings, whitespace, rows and separators.

## Information design

### Games

Games is the product's main work area. The current sidebar groups related
destinations, but **My Games**, **Game library**, **Add games** and **Update my
games** still open separate destinations. The agreed direction is one clear
Games workspace with obvious **On your card** and **In your folders** views.
Add and update should be contextual actions or filters in that workspace, not
extra destinations that make people guess where to start.

Keep one row or compact block per game. Group its base game, update and extra
content together. Make the comparison with the selected card easy to scan:
already on the card, ready to add, update ready, or extra content ready. Show
the right action beside that state. Keep source folder and scan freshness
available without making the title row technical.

Use square artwork without cropping away the image. Keep technical package
rows, title IDs and hashes in a detail panel. Search, filters, sorting and
virtualized rows should handle hundreds of games without creating a tall stack
of repeated panels.

### Card care and advanced tools

Keep card care as short task flows with a selected-card context, one primary
action, a plain preview and a visible result. Group low-frequency diagnostics
under Advanced. Only merge other screens after the first-run and common-task
review shows that people can still find the right action; do not combine them
into one long scrolling page.

### Responsive composition

Give each page one vertical scroll owner. At narrow widths, preserve the game
name, state and action; move technical detail into a disclosure or drawer.
Keep the content dense enough to compare many games while keeping controls
large enough for touch and keyboard use.

## Reference and maintenance

The adjacent NXVault Library is a useful reference for compact game grouping,
uncropped square Control icons, progressive detail, and clear ready/organized
states. Reuse those information-design lessons, then implement them with this
project's components, tokens and safety contract; do not copy its code or
assume its behaviors are already implemented here.

Update this guide when the palette, type, navigation, game grouping, voice or
content density changes. Record accepted direction here, link the supporting
UX audit, and keep current implementation status separate from planned work.
