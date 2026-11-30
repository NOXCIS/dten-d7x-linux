CC ?= gcc
CFLAGS ?= -Wall -Wextra -O2 -std=c11 -D_DEFAULT_SOURCE
CPPFLAGS = -Iinclude
LDFLAGS =

SRC = src/peer_frame.c src/serial_port.c src/hid_ch569.c src/main.c
OBJ = $(SRC:.c=.o)

PREFIX ?= /usr/local
BINDIR = $(PREFIX)/bin

.PHONY: all clean install test-frames

all: dtenctl

dtenctl: $(OBJ)
	$(CC) $(LDFLAGS) -o $@ $(OBJ)

src/%.o: src/%.c
	$(CC) $(CPPFLAGS) $(CFLAGS) -c -o $@ $<

install: dtenctl
	install -d $(DESTDIR)$(BINDIR)
	install -m 755 dtenctl $(DESTDIR)$(BINDIR)/

test-frames:
	python3 tests/verify_frames.py

clean:
	rm -f dtenctl $(OBJ)
