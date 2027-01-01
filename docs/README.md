# Tubcal on GitHub Pages

This folder is the site. Select the branch containing these files and the `/docs` folder as the GitHub Pages source. The empty `.nojekyll` file keeps the files static. No build, package installation, or server-side code is needed.

For a local preview, run `python3 -m http.server 8000 --bind 127.0.0.1 --directory docs` from the repository root and open [localhost](http://localhost:8000/). To test seeking in videos, use a static server with HTTP byte range support. The main page uses relative URLs. The 404 link and social preview image assume the public address [shio-t0.github.io/Tubcal](https://shio-t0.github.io/Tubcal/).

## Content and maintenance

- `index.html` holds the main copy, platform links, dialogs, FAQs, and a small SVG sprite. `assets/site.css` and `assets/site.js` handle the site, including the optional synthesized lake sound and day/evening setting.
- `assets/preview.js` and `assets/preview.css` handle the showcase. The player displays the cover until playback starts and uses native video controls. Only the day/evening setting persists locally.
- The download dialog checks public GitHub releases the first time it opens. It chooses the highest stable desktop version with each uploaded filename from `.github/workflows/desktop.yml`. Update the static links in `#desktop-download` periodically so the fallback stays current when the API is unavailable.
- Test the site under a project subpath. Check the showcase in both themes, with and without JavaScript. Test playback, seeking, replay, the mobile menu, downloads, keyboard navigation and reduced motion.

## Showcase

`assets/showcase.mp4` is the 80-second tour with sound. Its cover is `assets/showcase.jpg`. Both are 1920 × 1080 and shared across themes. When replacing the video, update the duration and accessible labels in `index.html`.

## Source recordings

The showcase and cover use source material from `assets/desktop/`. The webpage does not load these individual clips or screenshots. They come from the Linux desktop app running on a private 1440 × 900 virtual display. The capture session used a separate home folder, app state, cache and SQLite databases, with fictional subscriptions, watch history, reading progress, news, bookmarks and mail. Local services supplied example API and IMAP responses. The sample library uses the illustrations in `assets/art/` for thumbnails and covers.

To refresh a section, launch a debug build with the isolated profile and example data. Use the desktop app’s `TUBCAL_DRIVE` controls to select the section and theme. Capture the window with the pointer hidden for the still, then record the interactions with the pointer visible. Check for private details, empty states and connection warnings before exporting.

Use the lowercase section name and theme for both files, such as `videos-light.webp` and `videos-light.mp4`. Keep the 8∶5 aspect ratio and export silent H.264 MP4 at 24 fps with the playback metadata at the start of the file.

## Artwork and credits

The brush mark in `assets/mark.svg` is drawn for this site. Gilda Display and the grain texture come from the desktop app. The other local typefaces are Inter and Liberation Serif Italic. Their licenses are in `assets/fonts/`. The SVG sprite uses icons from the desktop app under the [Lucide license](assets/Lucide-LICENSE.txt).

The three WebP illustrations in `assets/art/` were made using the built-in image generation tool. `library.webp` is a nine-panel sheet displayed with CSS background positioning. These are the prompts used for each asset.

### `assets/art/lake.webp`

Ultra wide landscape 2:1 aspect ratio. An exquisite hand painted Japanese sumi-e ink wash landscape, with delicate watercolor on warm luminous bone ivory washi paper. A calm misty mountain lake in Japan at sunrise. Panoramic horizontal composition with large expanses of empty air. The sky is plain pale warm off-white paper with quiet even natural fine paper grain. The top 28 percent and the entire upper middle region are completely empty cream paper. On BOTH far outer edges, rising from the bottom corners up to about mid-height of the artwork, receding steeply toward the center in many layers, are craggy blue slate gray and desaturated jade-green mountains, finely detailed sumi-e dark pine forests, and layers of horizontal drifting luminous mist. Asymmetrical. At far left, very beautiful expressive detailed windswept Japanese pine tree with dark branches jutting in from the left edge, framing the left side in the lower half. At the RIGHT at x=86%, y=38%, one distinctive medium-small perfectly circular flat muted vermilion orange rising sun, visible above a distant pale mountain ridge (diameter 7% of the image width), and a few tiny black ink birds in flight nearby. The sun is the only warm color accent. The lake is still with faint horizontal lines and soft ink reflections, fades back to empty ivory at the bottom. In the center the valley opens far into luminous empty mist. Keep the highest contrast and all interesting details in the leftmost and rightmost 19% of the picture. Calm spacious, understated, premium fine art, amazing traditional dry-brush and organic watercolor details, visual depth, lighter in center. Full bleed edge to edge, no text, no writing or letters, no seals or signature, no frames, no people, no buildings, no UI elements.

### `assets/art/lake-preview.jpg`

Shared links use this 1774 × 887 JPEG. The built-in image generation tool used `lake.webp` as the source with the prompt below. The page background still uses the original illustration.

Edit the supplied lake illustration for a wide 2:1 link preview. Keep the original framing, paper, mountain silhouettes, pine, mist, lake, birds and orange sun unchanged. Add only two centered lines of type in the open sky. Set “Tubcal” in very large dark charcoal Gilda Display style serif type, regular weight, approximately 39% of the image width. Place “Your local hub” just beneath in smaller muted vermilion italic serif type about 28% of the image width. Center the text group around 42% of the image height. Preserve this spelling and capitalization. No quotation marks, periods, logos, borders, effects or extra text.

### `assets/art/coast.webp`

One gorgeous cinematic 16:9 horizontal color photograph for the cover of a slow-travel short film. The iconic coastal rail line of Kamakura, Japan on a glorious summer afternoon. A sunlit vintage forest green and buttercream Enoden train with glowing amber headlights, seen at a 3/4 angle from the front as it comes towards the camera a little to the left of the center, on rails that run along the sparkling turquoise sea. Sloped green edge, electric wires framing the left and leading towards the distance, soft clusters of hydrangeas, a strip of road on the coast. Calm open blue ocean with the very faint silhouette of Mount Fuji in the distance across the bay to the right. Tall billowing ivory cumulus clouds above in a vivid clear blue sky. Extremely beautiful, precise, warm, nostalgic, realistic Japanese travel photography on 35mm film with fine grain, dreamy light, captivating composition with rich shadows, glowing sunlit highlights and beautiful colors. The train is prominently framed as the focal point in the left half, big enough to see the detail, with ocean and sky visible to its right. Full bleed landscape, no borders, no overlay text, no legible letters, no logos or watermark, no frame or interface.

### `assets/art/library.webp`

Create one precise 3 by 3 contact sheet of NINE stunning cinematic film stills. Exactly three columns equal width and three rows equal height. The entire image is 16:9 horizontal landscape, each still is landscape 16:9. NO margins, NO borders, NO gaps, NO lettering anywhere. Each tile fills the entire cell to its edges. Consistent nostalgic subtle film grain, rich colors. The first six frames are different Japanese vignettes as beautiful realistic 35mm slow travel photographs.
TOP ROW left: a closeup of a ginger and white cat reclining in a sunbeam on a wooden windowsill, garden behind. TOP middle: early morning in lush green Kyoto, stone steps and a traditional temple gate surrounded by mossy trees, dappled sun, no people. TOP right: moody intimate closeup of a potter's hands shaping a bowl of wet clay on a wheel.
MIDDLE ROW left: intimate photo of a japanese cafe storefront in Kyoto, glowing orange lanterns, evening blue hour, dark tiled roofs and reflections on wet cobblestones. MIDDLE middle: camera looks out of a vintage train window at glittering blue sea, green bench, nostalgia. MIDDLE right: gorgeous aerial photograph of snow capped Mount Fuji, colors of sunset, distant lake and swirls of mist.
BOTTOM ROW three different original fine art movie stills. Bottom left: beautiful hand drawn anime film still, a black cat wearing a red scarf on a rooftop high above a coastal seaside village, cyan sky with fluffy clouds. Bottom middle: black and white photograph of a 1950s Japanese city tram in the rain taken from the street with a cinema noir look. Bottom right: beautiful Japanese anime landscape painting of a small traditional cottage in an amber field of flowers, enormous pink clouds at dusk, painterly and detailed.
The final contact sheet MUST be a regular edge-to-edge grid with nine separate scenes, sharp corners, no text, no watermark, no separators.
