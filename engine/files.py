"""Gets the text out of a file."""
import re


def read_file(p):
    """Text out of a file. Also Word and LibreOffice ones."""
    try:
        if p.lower().endswith(('.docx', '.odt')):
            import html, zipfile
            with zipfile.ZipFile(p) as z:
                x = z.read('word/document.xml' if p.lower().endswith('.docx') else 'content.xml').decode('utf-8', 'replace')
            x = re.sub(r'</w:p>|</text:p>|</text:h>|<w:br/>|<text:line-break/>', '\n', x)
            return html.unescape(re.sub(r'<[^>]+>', '', x))
        with open(p, 'rb') as f:
            d = f.read(8_000_000)
        if b'\0' in d[:2000]:
            return ''
        try:
            t = d.decode('utf-8')
        except UnicodeDecodeError:
            t = d.decode('cp1252', 'replace')
        if p.lower().endswith(('.html', '.htm')):
            t = re.sub(r'(?is)<(script|style).*?</\1>|<[^>]+>', ' ', t)
        return t
    except (OSError, KeyError, ValueError) as e:
        print('could not read', p, e)
        return ''
