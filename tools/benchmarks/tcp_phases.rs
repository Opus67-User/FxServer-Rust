use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    sync::Barrier,
    time::{Duration, Instant},
};

fn request<'a>(address: SocketAddr, message: &[u8], buffer: &'a mut [u8]) -> ([u128; 3], &'a [u8]) {
    let start = Instant::now();
    let mut stream = TcpStream::connect(address).unwrap();
    let connected = Instant::now();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.set_nodelay(true).unwrap();
    stream.write_all(message).unwrap();
    let mut count = stream.read(buffer).unwrap();
    let first = Instant::now();
    assert!(count > 0);
    while !buffer[..count].ends_with(b"\r\n0\r\n\r\n") {
        let n = stream.read(&mut buffer[count..]).unwrap();
        assert!(n > 0, "missing final chunk");
        count += n;
    }
    let elapsed = start.elapsed();
    assert_eq!(
        stream.read(&mut [0]).unwrap(),
        0,
        "expected connection close"
    );
    let response = &buffer[..count];
    assert!(response.starts_with(b"HTTP/1.1 200 OK\r\n"));
    let header = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let chunk = &response[header + 4..];
    let line = chunk.windows(2).position(|w| w == b"\r\n").unwrap();
    let size = usize::from_str_radix(std::str::from_utf8(&chunk[..line]).unwrap(), 16).unwrap();
    let body = chunk[line + 2..].strip_suffix(b"\r\n0\r\n\r\n").unwrap();
    assert_eq!(size, body.len(), "expected one complete JSON chunk");
    (
        [
            connected.duration_since(start).as_nanos(),
            first.duration_since(connected).as_nanos(),
            elapsed.as_nanos(),
        ],
        body,
    )
}

fn main() {
    let mut args = std::env::args().skip(1);
    let port = args.next().unwrap().parse::<u16>().unwrap();
    let workers = args.next().unwrap().parse::<usize>().unwrap();
    let count = args.next().unwrap().parse::<usize>().unwrap();
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let message = format!(
        "GET /dynamic.json HTTP/1.1\r\nHost: {address}\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n"
    );
    let mut buffer = [0; 4096];
    let (_, expected) = request(address, message.as_bytes(), &mut buffer);
    let barrier = Barrier::new(workers + 1);
    let (elapsed, samples) = std::thread::scope(|scope| {
        let run = || {
            let mut buffer = [0; 4096];
            let mut rows = Vec::with_capacity(count);
            barrier.wait();
            for _ in 0..count {
                let (row, body) = request(address, message.as_bytes(), &mut buffer);
                assert_eq!(body, expected);
                rows.push(row);
            }
            rows
        };
        let handles: Vec<_> = (0..workers).map(|_| scope.spawn(run)).collect();
        let start = Instant::now();
        barrier.wait();
        let samples: Vec<_> = handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect();
        (start.elapsed(), samples)
    });
    println!("{}", elapsed.as_nanos());
    println!("{}", std::str::from_utf8(expected).unwrap());
    for [connect, first, total] in samples {
        println!("{connect} {first} {total}");
    }
}
