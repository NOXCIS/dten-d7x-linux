CC ?= gcc
CFLAGS ?= -Wall -Wextra -O2 -std=c11 -D_DEFAULT_SOURCE -fPIC
CPPFLAGS = -Iinclude -Isrc
LDLIBS = -ldl -lm

CORE = src/crc.c src/pack.c src/parse.c src/assets.c src/recipe.c
TRANS = src/ft4222_shim.c src/transport.c
LIB_OBJ = $(CORE:.c=.o) $(TRANS:.c=.o)
CH567_OBJ = src/ch567ctl.o src/ch567_report.o src/ch567_hidraw.o

PREFIX ?= /usr/local
LIBDIR = $(PREFIX)/lib
INCDIR = $(PREFIX)/include
BINDIR = $(PREFIX)/bin

.PHONY: all check clean install

all: libsc1233.so libsc1233.a sc1233ctl ch567ctl

libsc1233.so: $(LIB_OBJ)
	$(CC) -shared -o $@ $(LIB_OBJ) $(LDLIBS)

libsc1233.a: $(LIB_OBJ)
	ar rcs $@ $(LIB_OBJ)

sc1233ctl: src/sc1233ctl.o libsc1233.a
	$(CC) $(LDFLAGS) -o $@ src/sc1233ctl.o libsc1233.a $(LDLIBS)

ch567ctl: $(CH567_OBJ)
	$(CC) $(LDFLAGS) -o $@ $(CH567_OBJ)

tests/test_units: tests/test_units.o libsc1233.a
	$(CC) $(LDFLAGS) -o $@ tests/test_units.o libsc1233.a $(LDLIBS)

tests/test_ch567: tests/test_ch567.o src/ch567_report.o
	$(CC) $(LDFLAGS) -o $@ tests/test_ch567.o src/ch567_report.o

check: tests/test_units tests/test_ch567
	./tests/test_units
	./tests/test_ch567

%.o: %.c
	$(CC) $(CPPFLAGS) $(CFLAGS) -c -o $@ $<

install: all
	install -d $(DESTDIR)$(LIBDIR) $(DESTDIR)$(INCDIR) $(DESTDIR)$(BINDIR)
	install -m 755 libsc1233.so $(DESTDIR)$(LIBDIR)/
	install -m 644 libsc1233.a $(DESTDIR)$(LIBDIR)/
	install -m 644 include/sc1233.h $(DESTDIR)$(INCDIR)/
	install -m 755 sc1233ctl $(DESTDIR)$(BINDIR)/
	install -m 755 ch567ctl $(DESTDIR)$(BINDIR)/

clean:
	rm -f $(LIB_OBJ) $(CH567_OBJ) src/sc1233ctl.o tests/test_units.o tests/test_ch567.o \
	      libsc1233.so libsc1233.a sc1233ctl ch567ctl tests/test_units \
	      tests/test_ch567
