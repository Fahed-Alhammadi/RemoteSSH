"""Writes the neutral sample website used for screenshots and end-to-end runs.
Usage: python demo_site.py <dir> remote|local"""
import os, sys, time
from datetime import datetime

def page(path, title, paragraphs):
    with open(path, 'w', newline='\n') as f:
        f.write(f'<!doctype html><html lang="en"><head><meta charset="utf-8"><title>{title} | Acme</title>\n')
        f.write('<link rel="stylesheet" href="/css/site.css"></head><body><main>\n')
        for i in range(1, paragraphs + 1):
            f.write(f'<p>Acme builds simple tools for small teams. This is sample text for the {title} page, paragraph {i}.</p>\n')
        f.write('</main><script src="/js/site.js"></script></body></html>\n')

def touch(path, when):
    t = time.mktime(datetime.strptime(when, '%Y-%m-%d %H:%M').timetuple())
    os.utime(path, (t, t))

def write(path, text):
    with open(path, 'w', newline='\n') as f:
        f.write(text)

def main(d, kind):
    for sub in ('css', 'images', 'js'):
        os.makedirs(os.path.join(d, sub), exist_ok=True)
    j = lambda *p: os.path.join(d, *p)
    page(j('about.html'), 'About', 70)
    page(j('contact.html'), 'Contact', 56)
    page(j('pricing.html'), 'Pricing', 100)
    write(j('robots.txt'), 'User-agent: *\nAllow: /\nSitemap: https://www.example.com/sitemap.xml\n')
    write(j('css', 'site.css'), 'body{font:16px/1.5 system-ui;margin:0}\nmain{max-width:42rem;margin:auto}\n')
    write(j('js', 'site.js'), 'document.documentElement.classList.add("js")\n')
    with open(j('images', 'hero.jpg'), 'wb') as f:
        f.write(os.urandom(4096))
    if kind == 'remote':
        page(j('index.html'), 'Home', 130)
        os.makedirs(j('downloads'), exist_ok=True)
        write(j('downloads', 'readme.txt'), 'Acme brochure\n')
        write(j('.htaccess'), 'ErrorDocument 404 /404.html\nOptions -Indexes\n')
        page(j('404.html'), 'Not found', 14)
        with open(j('favicon.ico'), 'wb') as f:
            f.write(os.urandom(15086))
        urls = ''.join(f'<url><loc>https://www.example.com/{p}.html#s{i}</loc><changefreq>weekly</changefreq></url>\n'
                       for p in ('index', 'about', 'contact', 'pricing', 'team', 'careers') for i in range(1, 7))
        write(j('sitemap.xml'), '<?xml version="1.0" encoding="UTF-8"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n' + urls + '</urlset>\n')
        for n in os.listdir(d):
            touch(j(n), '2026-11-29 22:11')
        touch(j('.htaccess'), '2026-11-12 13:00'); touch(j('404.html'), '2026-11-12 13:00')
        touch(j('favicon.ico'), '2026-11-05 13:00'); touch(j('robots.txt'), '2026-11-30 13:00')
    else:
        page(j('index.html'), 'Home', 140)
        page(j('team.html'), 'Team', 46)
        page(j('careers.html'), 'Careers', 62)
        for n in ('css', 'images', 'js'):
            touch(j(n), '2026-12-05 19:47')
        for n, when in (('about.html', '2026-12-02 11:04'), ('careers.html', '2026-12-05 09:40'), ('contact.html', '2026-12-01 09:33'),
                        ('index.html', '2026-12-03 15:12'), ('pricing.html', '2026-12-03 16:17'), ('robots.txt', '2026-11-10 09:00'),
                        ('team.html', '2026-12-05 09:12')):
            touch(j(n), when)

if __name__ == '__main__':
    main(*sys.argv[1:3])
