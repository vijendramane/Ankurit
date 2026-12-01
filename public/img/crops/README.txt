Crop photos (one per crop). Your own photo always wins over the automatic one.

EASIEST — let the tool fetch sharp field photos for every crop (run on your PC, needs internet):
    node tools/get-crop-photos.js            crops that have no photo yet
    node tools/get-crop-photos.js onion,tur  replace just these
    node tools/get-crop-photos.js --all      refresh all downloaded ones (keeps your own)
  Then open photo-review.html, delete any you don't like, and push.
  CREDITS.csv lists the photographer and licence of each downloaded photo.

YOUR OWN PHOTO — name it with the crop id:  mango.jpg  onion.jpg  methi.jpg  kothimbir.png
  (ids: the id:'...' value of each crop in public/js/data.js; "Date Palm.webp" also works)
  Best: landscape (wider than tall), at least 1200 x 750 pixels, under 400 KB, the plant in the field.
