### Embedded PDF

- Show up to 4096 images in one document, so a document with one MathJax SVG
  image for each formula keeps each formula (#157). The limit was 256. The
  limit of 1024 image sources now counts only the sources that fail. An SVG
  image keeps only its file bytes in memory until the PDF is written, so the
  image data limit of a document also limits the memory of SVG images.
