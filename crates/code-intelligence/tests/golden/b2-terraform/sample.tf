resource "aws_s3_bucket" "example" {
  bucket = "example-bucket"
}

variable "region" {
  type    = string
  default = "us-east-1"
}
