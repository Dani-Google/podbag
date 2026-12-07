terraform {
  backend "s3" {
    key          = "podbag/terraform-aws/prod/tokyo/terraform.tfstate"
    encrypt      = true
    use_lockfile = true
  }
}
