# The build context is allowlisted. No database or application data enters these stages.
FROM golang:1.27.4-alpine@sha256:70bd7ddea8b6cbe5d6943cde279d6b67feb10cc924fb9100d1d8757c1575b280 AS go-deps
ENV CGO_ENABLED=0 GOTOOLCHAIN=local
WORKDIR /src
COPY core/go.mod core/go.sum ./
RUN go mod download && go mod verify

FROM go-deps AS go-core
COPY core/*.go ./
COPY tests/fixtures/agent_schema.sql /tests/fixtures/
RUN go test -mod=readonly -trimpath ./... && \
    go build -mod=readonly -buildvcs=false -trimpath -ldflags="-s -w" -o /out/wallos-core .

FROM php:8.3.38-fpm-alpine3.24@sha256:65835313b99a034597806dd4c608e95febde69e1e0b354d8669c0ad149c1a4ee AS php-build
ARG SECURITY_REFRESH=2026-12-26
RUN set -eux; \
    echo "Refreshing Alpine packages (${SECURITY_REFRESH})"; \
    apk upgrade --no-cache; \
    apk add --no-cache dumb-init shadow libpng libjpeg-turbo freetype curl libgomp icu-libs icu-data-full \
        'nginx>=1.30.9' dcron tzdata imagemagick imagemagick-jpeg imagemagick-webp libzip sqlite libwebp; \
    apk add --no-cache --virtual .build-deps $PHPIZE_DEPS libpng-dev libjpeg-turbo-dev freetype-dev \
        libwebp-dev icu-dev libzip-dev imagemagick-dev; \
    docker-php-ext-configure gd --with-freetype --with-jpeg --with-webp; \
    docker-php-ext-install -j4 calendar gd intl zip; \
    curl -fsSL --retry 3 https://pecl.php.net/get/imagick-3.8.1.tgz -o /tmp/imagick.tgz; \
    echo "3a3587c0a524c17d0dad9673a160b90cd776e836838474e173b549ed864352ee  /tmp/imagick.tgz" | sha256sum -c -; \
    pecl install /tmp/imagick.tgz; \
    docker-php-ext-enable imagick; \
    apk del .build-deps; \
    php -r 'foreach (["pdo_sqlite","sqlite3","calendar","gd","intl","zip","imagick","sodium"] as $e) if (!extension_loaded($e)) exit(1);'; \
    mkdir -p /var/cache/nginx /var/log/cron /etc/crontabs; \
    rm -rf /tmp/pear /tmp/imagick.tgz /usr/src/php* /usr/local/include/php /root/.pearrc; \
    rm -f /etc/nginx/nginx.conf /etc/crontabs/root; \
    printf '\npm.max_children = 15\npm.max_requests = 500\n' >> /usr/local/etc/php-fpm.d/zz-docker.conf

# Keep one application-free runtime layer, without compiler or dependency caches.
FROM scratch AS runtime
COPY --from=php-build / /
ENV PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin PHP_INI_DIR=/usr/local/etc/php
WORKDIR /var/www/html
EXPOSE 80
STOPSIGNAL SIGTERM
ENTRYPOINT ["dumb-init", "--single-child", "--"]
HEALTHCHECK --interval=2m --timeout=5s --start-period=20s --start-interval=5s --retries=3 \
    CMD ["curl", "-fsS", "http://127.0.0.1/health.php"]
CMD ["/var/www/html/startup.sh"]

FROM runtime AS site
RUN mkdir -p /site && mkdir -m 0755 /site/api /site/endpoints /site/images /site/includes /site/libs /site/migrations /site/scripts /site/styles /site/webfonts
COPY *.php robots.txt service-worker.js cronjobs /site/
COPY --chmod=0755 startup.sh /site/startup.sh
RUN sed -i 's/\r$//' /site/startup.sh
COPY api/ /site/api/
COPY endpoints/ /site/endpoints/
COPY images/ /site/images/
COPY includes/ /site/includes/
COPY libs/ /site/libs/
COPY migrations/ /site/migrations/
COPY scripts/ /site/scripts/
COPY styles/ /site/styles/
COPY webfonts/ /site/webfonts/
FROM runtime AS cron
COPY cronjobs /tmp/release-cron
RUN dos2unix /tmp/release-cron && chmod 0600 /tmp/release-cron
FROM runtime
COPY --from=go-core /out/wallos-core /usr/local/bin/wallos-core
COPY --from=site /site/ /var/www/html/
COPY --from=cron --chmod=0600 /tmp/release-cron /etc/crontabs/root
COPY nginx.conf /etc/nginx/nginx.conf
COPY docker/php/zz-wallos-performance.ini docker/php/zz-security.ini /usr/local/etc/php/conf.d/
COPY docker/php/zzz-wallos-security.conf /usr/local/etc/php-fpm.d/zzz-wallos-security.conf

ARG RELEASE_ID=local
LABEL local.release.id="${RELEASE_ID}"
