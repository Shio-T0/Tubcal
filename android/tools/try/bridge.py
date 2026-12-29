"""A stand-in for Proton Mail Bridge: STARTTLS on 1143 and 1025 in front of GreenMail's plain ports."""
import asyncio, ssl
tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); tls.load_cert_chain('c.pem', 'k.pem')
async def pipe(r, w):
    try:
        while b := await r.read(65536):
            w.write(b); await w.drain()
    except Exception: pass
    finally:
        w.close()
def serve(back, smtp):
    async def one(r, w):
        try:
            br, bw = await asyncio.open_connection('127.0.0.1', back)
            w.write(await br.readline())
            while line := (await r.readline()).decode(errors='replace').strip():
                word = line.upper().split()
                if smtp:
                    if word[0] in ('EHLO', 'HELO'): w.write(b'250-bridge\r\n250 STARTTLS\r\n'); continue
                    if word[0] == 'STARTTLS': w.write(b'220 go on\r\n')
                    else: w.write(b'530 STARTTLS first\r\n'); continue
                else:
                    if word[1] == 'CAPABILITY': w.write(f'* CAPABILITY IMAP4rev1 STARTTLS\r\n{line.split()[0]} OK done\r\n'.encode()); continue
                    if word[1] == 'STARTTLS': w.write(f'{line.split()[0]} OK begin\r\n'.encode())
                    else: w.write(f'{line.split()[0]} NO STARTTLS first\r\n'.encode()); continue
                await w.drain(); await w.start_tls(tls)
                print('tls', back, flush=True)
                await asyncio.gather(pipe(r, bw), pipe(br, w)); return
        except Exception as e: print('gone', back, repr(e), flush=True)
    return one
async def main():
    a = await asyncio.start_server(serve(3143, False), '127.0.0.1', 1143)
    b = await asyncio.start_server(serve(3025, True), '127.0.0.1', 1025)
    await asyncio.gather(a.serve_forever(), b.serve_forever())
asyncio.run(main())
