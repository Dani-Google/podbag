FROM busybox:1.37.0
COPY healthz /www/healthz
COPY usage /www/cgi-bin/usage
USER 65532:65532
EXPOSE 8080
CMD ["httpd","-f","-p","8080","-h","/www"]
