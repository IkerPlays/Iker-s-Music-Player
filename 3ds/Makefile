ifeq ($(strip $(DEVKITARM)),)
$(error "DEVKITARM no está definido: usa la imagen devkitpro/devkitarm")
endif

TOPDIR ?= $(CURDIR)
include $(DEVKITARM)/3ds_rules

TARGET   := IkersMusic
BUILD    := build
SOURCES  := source vendor
INCLUDES := source vendor
ROMFS    := romfs

APP_TITLE       := Iker's Music Player
APP_DESCRIPTION := Música con letras sincronizadas
APP_AUTHOR      := Iker's Studio
ICON            := assets/icon.png

ARCH    := -march=armv6k -mtune=mpcore -mfloat-abi=hard -mtp=soft
CFLAGS  := -g -Wall -O2 -mword-relocations -ffunction-sections $(ARCH) $(INCLUDE) -D__3DS__ -D_GNU_SOURCE
CFLAGS  += -DAPP_VERSION=\"$(APP_VERSION)\"
ASFLAGS := -g $(ARCH)
LDFLAGS := -specs=3dsx.specs -g $(ARCH) -Wl,-Map,$(notdir $*.map)
LIBS    := -lcurl -lmbedtls -lmbedx509 -lmbedcrypto -lz -lopusfile -lopus -lvorbisidec -logg \
           -lcitro2d -lcitro3d -lctru -lm
LIBDIRS := $(CTRULIB) $(PORTLIBS)

ifneq ($(BUILD),$(notdir $(CURDIR)))

export OUTPUT      := $(CURDIR)/$(TARGET)
export TOPDIR      := $(CURDIR)
export VPATH       := $(foreach dir,$(SOURCES),$(CURDIR)/$(dir))
export DEPSDIR     := $(CURDIR)/$(BUILD)
export APP_VERSION := $(strip $(shell cat $(CURDIR)/../VERSION))

CFILES := $(foreach dir,$(SOURCES),$(notdir $(wildcard $(dir)/*.c)))

export LD        := $(CC)
export OFILES    := $(CFILES:.c=.o)
export INCLUDE   := $(foreach dir,$(INCLUDES),-I$(CURDIR)/$(dir)) \
                    $(foreach dir,$(LIBDIRS),-I$(dir)/include) -I$(PORTLIBS)/include/opus -I$(CURDIR)/$(BUILD)
export LIBPATHS  := $(foreach dir,$(LIBDIRS),-L$(dir)/lib)
export _3DSXDEPS := $(OUTPUT).smdh
export APP_ICON  := $(TOPDIR)/$(ICON)
export _3DSXFLAGS += --smdh=$(OUTPUT).smdh --romfs=$(CURDIR)/$(ROMFS)

.PHONY: all clean

all: $(BUILD)
	@$(MAKE) --no-print-directory -C $(BUILD) -f $(CURDIR)/Makefile

$(BUILD):
	@mkdir -p $@

clean:
	@rm -rf $(BUILD) $(TARGET).3dsx $(TARGET).smdh $(TARGET).elf $(TARGET).cia $(TARGET).bnr $(TARGET).icn

else

$(OUTPUT).3dsx: $(OUTPUT).elf $(OUTPUT).smdh
$(OUTPUT).elf: $(OFILES)

-include $(DEPSDIR)/*.d

endif
