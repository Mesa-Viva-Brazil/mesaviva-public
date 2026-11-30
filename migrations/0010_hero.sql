-- Photo behind the diner menu's hero (static/photos/<hero_photo>-800.webp and -1600.webp).
-- NULL keeps the plain cream hero.
ALTER TABLE restaurants ADD COLUMN hero_photo TEXT;
UPDATE restaurants SET hero_photo = 'hero/casa-oliva' WHERE slug LIKE 'casa-oliva%';
